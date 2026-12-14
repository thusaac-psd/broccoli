// A client for obs-websocket (protocol 5), the remote control built into
// OBS Studio 28 and later: what the dock talks to OBS through.

import { obsAuthentication } from './sha256.ts';

/** The address OBS listens on by default, on the machine the dock runs in. */
export const OBS_ADDRESS = 'ws://127.0.0.1:4455';

/** How the dock stands with OBS. */
export type ObsLink =
  /** Opening, or signing in. */
  | 'connecting'
  | 'connected'
  /** OBS refused the password: nothing is tried until it changes. */
  | 'wrong-password'
  /** Nothing answers: OBS is closed, or its WebSocket server is off. */
  | 'unreachable';

/** What the dock needs of a WebSocket; a test hands in its own. */
export interface Socket {
  send(data: string): void;
  close(): void;
  onopen: (() => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onclose: ((event: { code: number }) => void) | null;
}

export interface ObsEvent {
  eventType: string;
  eventData?: Record<string, unknown>;
}

/** A request OBS refused, with its status code and comment. */
export class ObsRefused extends Error {
  readonly code: number;
  constructor(requestType: string, code: number, comment: string) {
    super(`${requestType}: ${code}${comment ? ` ${comment}` : ''}`);
    this.code = code;
  }
}

/** obs-websocket's close code for a wrong password. */
const AUTH_FAILED = 4009;
/** Events the dock follows: general, scenes and outputs. */
const EVENTS = 1 | 4 | 64;
const REQUEST_TIMEOUT_MS = 5_000;
const FIRST_RETRY_MS = 1_000;
const MOST_RETRY_MS = 10_000;

interface Options {
  address: string;
  password: string;
  open: (address: string) => Socket;
  onLink: (link: ObsLink) => void;
  onEvent: (event: ObsEvent) => void;
}

interface Pending {
  resolve: (data: unknown) => void;
  reject: (error: Error) => void;
  timer: ReturnType<typeof setTimeout>;
}

/**
 * Keeps a connection to OBS open: signs in, reopens with a growing wait
 * when OBS goes away, and stops trying after a wrong password.
 */
export class ObsSocket {
  private readonly options: Options;
  private socket: Socket | null = null;
  private identified = false;
  private stopped = false;
  private retries = 0;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private nextId = 1;
  private readonly pending = new Map<string, Pending>();

  constructor(options: Options) {
    this.options = options;
  }

  start(): void {
    this.stopped = false;
    this.open();
  }

  stop(): void {
    this.stopped = true;
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    this.socket?.close();
    this.socket = null;
    this.fail(new Error('stopped'));
  }

  get connected(): boolean {
    return this.identified;
  }

  /** Sends `requestType` and resolves with its answer's data. */
  request<T = Record<string, unknown>>(
    requestType: string,
    requestData?: Record<string, unknown>,
  ): Promise<T> {
    const socket = this.socket;
    if (!socket || !this.identified) {
      return Promise.reject(new Error('OBS is not connected'));
    }
    const requestId = String(this.nextId++);
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(requestId);
        reject(new Error(`${requestType}: no answer`));
      }, REQUEST_TIMEOUT_MS);
      this.pending.set(requestId, {
        resolve: resolve as (data: unknown) => void,
        reject,
        timer,
      });
      socket.send(
        JSON.stringify({
          op: 6,
          d: { requestType, requestId, requestData },
        }),
      );
    });
  }

  private open(): void {
    if (this.stopped) return;
    this.options.onLink('connecting');
    let socket: Socket;
    try {
      socket = this.options.open(this.options.address);
    } catch {
      this.closed(0);
      return;
    }
    this.socket = socket;
    this.identified = false;
    socket.onmessage = (event) => this.receive(socket, event.data);
    socket.onclose = (event) => {
      if (this.socket === socket) this.closed(event.code);
    };
  }

  private closed(code: number): void {
    this.socket = null;
    this.identified = false;
    this.fail(new Error('OBS closed the connection'));
    if (this.stopped) return;
    if (code === AUTH_FAILED) {
      this.options.onLink('wrong-password');
      return;
    }
    this.options.onLink('unreachable');
    const wait = Math.min(FIRST_RETRY_MS * 2 ** this.retries, MOST_RETRY_MS);
    this.retries += 1;
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      this.open();
    }, wait);
  }

  private fail(error: Error): void {
    for (const [id, pending] of this.pending) {
      clearTimeout(pending.timer);
      pending.reject(error);
      this.pending.delete(id);
    }
  }

  private receive(socket: Socket, raw: unknown): void {
    if (typeof raw !== 'string') return;
    let message: { op?: number; d?: Record<string, unknown> };
    try {
      message = JSON.parse(raw) as typeof message;
    } catch {
      return;
    }
    const d = message.d ?? {};
    switch (message.op ?? -1) {
      case 0: {
        // Hello: sign in, with the password when OBS asks for one.
        const auth = d.authentication as
          | { challenge: string; salt: string }
          | undefined;
        socket.send(
          JSON.stringify({
            op: 1,
            d: {
              rpcVersion: 1,
              eventSubscriptions: EVENTS,
              ...(auth
                ? {
                    authentication: obsAuthentication(
                      this.options.password,
                      auth.salt,
                      auth.challenge,
                    ),
                  }
                : {}),
            },
          }),
        );
        return;
      }
      case 2:
        this.identified = true;
        this.retries = 0;
        this.options.onLink('connected');
        return;
      case 5:
        this.options.onEvent(d as unknown as ObsEvent);
        return;
      case 7: {
        const pending = this.pending.get(String(d.requestId));
        if (!pending) return;
        this.pending.delete(String(d.requestId));
        clearTimeout(pending.timer);
        const status = d.requestStatus as
          | { result: boolean; code: number; comment?: string }
          | undefined;
        if (status?.result) pending.resolve(d.responseData ?? {});
        else
          pending.reject(
            new ObsRefused(
              String(d.requestType),
              status?.code ?? 0,
              status?.comment ?? '',
            ),
          );
        return;
      }
      default:
        // Other operations (reidentify, batches) the dock never asks for.
        return;
    }
  }
}
