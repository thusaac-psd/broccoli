/**
 * What became of each request the app sent through the API client: the
 * status the server answered with, or that it never answered. The app
 * watches these to notice, from the contestant's side, a server that fails
 * or cannot be reached (and to tell operators, see the web app's
 * `client-issues`).
 */
export interface RequestOutcome {
  method: string;
  /** The request's URL, as sent. */
  url: string;
  /** The answer's status; `null` when the server never answered. */
  status: number | null;
}

type Listener = (outcome: RequestOutcome) => void;

const listeners = new Set<Listener>();

/** Calls `listener` for each request that settles; returns the unsubscribe. */
export function onRequestOutcome(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function reportRequestOutcome(outcome: RequestOutcome): void {
  for (const listener of listeners) {
    try {
      listener(outcome);
    } catch {
      // A watcher's failure never fails the request it watches.
    }
  }
}

function methodOf(input: RequestInfo | URL, init?: RequestInit): string {
  if (init?.method) return init.method.toUpperCase();
  if (typeof Request !== 'undefined' && input instanceof Request) {
    return input.method.toUpperCase();
  }
  return 'GET';
}

function urlOf(input: RequestInfo | URL): string {
  if (typeof input === 'string') return input;
  if (input instanceof URL) return input.toString();
  return input.url;
}

/**
 * `fetch`, reporting the outcome. An abort is the caller's choice, not the
 * server's failure, and is not reported.
 */
export async function fetchReportingOutcome(
  input: RequestInfo | URL,
  init?: RequestInit,
): Promise<Response> {
  const method = methodOf(input, init);
  const url = urlOf(input);
  try {
    const response = await fetch(input, init);
    reportRequestOutcome({ method, url, status: response.status });
    return response;
  } catch (error) {
    if (!(error instanceof DOMException && error.name === 'AbortError')) {
      reportRequestOutcome({ method, url, status: null });
    }
    throw error;
  }
}
