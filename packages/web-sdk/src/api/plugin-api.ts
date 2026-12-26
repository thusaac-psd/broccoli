// A client for a plugin's HTTP API, which the host serves under
// `<api base>/p/<plugin id>`. The host knows nothing about the plugin: the
// plugin names itself and its own paths.

import type { IdempotentResult } from '@/hooks/idempotency';

import { RequestError } from './errors.ts';

/** What a plugin request may send: JSON-serializable data, or a raw body. */
export type PluginRequestBody = FormData | Blob | object | undefined;

/** The methods `PluginApi.send` sends with. */
export type PluginSendMethod = 'POST' | 'PUT' | 'DELETE';

export interface PluginApi {
  /**
   * GET `path` (with its query string, if any) and read the reply. A reply
   * the server tagged (`ETag`, a shared read) is asked for again with
   * `If-None-Match`, and an unchanged one (304) is the reply held.
   */
  get<T>(path: string): Promise<T>;
  /**
   * POST `body` to `path` with an idempotency key bound to the request, so a
   * retry after a lost reply is replayed instead of acting twice. Resolves to
   * where the operation stands: settled (with the reply, or no data when an
   * earlier send already succeeded), or not settled, which the caller must
   * handle by refetching and telling the user to check before sending again.
   * Rejects with a `RequestError` when the request failed, and with an
   * `AbortError` once `signal` aborts it: the request may have taken effect,
   * and sending the same one again reuses its key.
   */
  post<T>(
    path: string,
    body?: PluginRequestBody,
    signal?: AbortSignal,
  ): Promise<IdempotentResult<T>>;
  /**
   * Sends `body` to `path` once, with no idempotency key, and reads the
   * reply: for a request that does no harm when it runs twice, as a PUT or a
   * DELETE does none. Rejects with a `RequestError` when it failed.
   */
  send<T>(
    method: PluginSendMethod,
    path: string,
    body?: PluginRequestBody,
  ): Promise<T>;
  /** The raw authenticated response, for streams and other non-JSON replies. */
  fetch(path: string, init?: RequestInit): Promise<Response>;
}

type Fetch = (input: string, init?: RequestInit) => Promise<Response>;

/** Sends `request` idempotently and settles it (`settleIdempotent`). */
export type SendSettled = <T>(
  operation: unknown,
  request: (idempotencyKey: string) => Promise<T>,
) => Promise<IdempotentResult<T>>;

/**
 * The reply body: undefined when empty, else parsed as JSON. A body that is
 * not JSON is returned as its text, unless it claims to be JSON (then it is
 * an `INVALID_RESPONSE`). The plugin proxy may send no content type at all.
 */
async function readBody(response: Response): Promise<unknown> {
  const text = await response.text();
  if (!text) return undefined;
  try {
    return JSON.parse(text);
  } catch {
    const type = response.headers.get('content-type') ?? '';
    if (type.includes('json')) {
      throw new RequestError(response.status, 'INVALID_RESPONSE');
    }
    return text;
  }
}

async function toError(response: Response): Promise<RequestError> {
  const body = await readBody(response).catch(() => undefined);
  return RequestError.fromResponse(response, body);
}

function encode(body: PluginRequestBody): {
  body?: BodyInit;
  headers: Record<string, string>;
} {
  if (body === undefined) return { headers: {} };
  if (
    (typeof FormData !== 'undefined' && body instanceof FormData) ||
    (typeof Blob !== 'undefined' && body instanceof Blob)
  ) {
    // The browser sets the multipart boundary or the blob's type itself.
    return { body: body as BodyInit, headers: {} };
  }
  return {
    body: JSON.stringify(body),
    headers: { 'Content-Type': 'application/json' },
  };
}

export function createPluginApi({
  fetch,
  baseUrl,
  pluginId,
  sendSettled,
}: {
  /** An authenticated fetch for absolute URLs. */
  fetch: Fetch;
  /** The absolute API base URL, e.g. `https://oj.example/api/v1`. */
  baseUrl: string;
  pluginId: string;
  sendSettled: SendSettled;
}): PluginApi {
  const root = `${baseUrl.replace(/\/+$/, '')}/p/${encodeURIComponent(pluginId)}`;

  const send = (path: string, init?: RequestInit) =>
    fetch(`${root}${path}`, init).catch((cause: unknown) => {
      if (cause instanceof DOMException && cause.name === 'AbortError') {
        throw cause;
      }
      throw RequestError.network(cause);
    });

  async function request<T>(path: string, init?: RequestInit): Promise<T> {
    const response = await send(path, init);
    if (!response.ok) throw await toError(response);
    return (await readBody(response)) as T;
  }

  // The last tagged reply of each GET path, sent back as `If-None-Match`.
  const tagged = new Map<string, { etag: string; body: unknown }>();

  async function get<T>(path: string): Promise<T> {
    const held = tagged.get(path);
    const response = await send(
      path,
      held ? { headers: { 'If-None-Match': held.etag } } : undefined,
    );
    if (response.status === 304 && held) return held.body as T;
    if (!response.ok) throw await toError(response);
    const body = await readBody(response);
    const etag = response.headers.get('ETag');
    if (etag) tagged.set(path, { etag, body });
    else tagged.delete(path);
    return body as T;
  }

  return {
    fetch: send,
    get,
    send: (method, path, body) => request(path, { method, ...encode(body) }),
    post: (path, body, signal) => {
      const encoded = encode(body);
      return sendSettled({ pluginId, path, body }, (key) =>
        request(path, {
          method: 'POST',
          headers: { 'Idempotency-Key': key, ...encoded.headers },
          body: encoded.body,
          signal,
        }),
      );
    },
  };
}
