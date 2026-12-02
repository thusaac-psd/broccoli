import { errorKind, RequestError } from '../api/errors.ts';
import { nextPollDelay } from '../hooks/poll.ts';

// One contest page's live stream (`GET /contests/{id}/events`): the server
// says when something the page shows changed, and the page reads it again
// then instead of on a timer. Every event is a hint: a view that hears them
// still polls, slowly (`livePace`), and goes back to its usual pace whenever
// the stream is down, refused or switched off.

/** The first wait before asking for a stream again after it failed. */
export const LIVE_RETRY_MS = 2_000;

/** A stream event as the server sends it. */
export interface LiveFrame {
  event: string;
  id: string | null;
  data: string;
}

/**
 * Splits the text of a `text/event-stream` into its events, returning them
 * and the text left over (an event not yet complete). Comments (heartbeats)
 * and fields other than `event`, `id` and `data` are dropped.
 */
export function parseFrames(text: string): {
  frames: LiveFrame[];
  rest: string;
} {
  const frames: LiveFrame[] = [];
  const normalized = text.replace(/\r\n?/g, '\n');
  const blocks = normalized.split('\n\n');
  const rest = blocks.pop() ?? '';
  for (const block of blocks) {
    let event = 'message';
    let id: string | null = null;
    const data: string[] = [];
    let any = false;
    for (const line of block.split('\n')) {
      if (line === '' || line.startsWith(':')) continue;
      const colon = line.indexOf(':');
      const field = colon === -1 ? line : line.slice(0, colon);
      let value = colon === -1 ? '' : line.slice(colon + 1);
      if (value.startsWith(' ')) value = value.slice(1);
      if (field === 'event') event = value;
      else if (field === 'id') id = value;
      else if (field === 'data') data.push(value);
      else continue;
      any = true;
    }
    if (any) frames.push({ event, id, data: data.join('\n') });
  }
  return { frames, rest };
}

/** What a live stream is doing. */
export type LiveState =
  /** Connected: views hear of changes and poll only slowly. */
  | 'live'
  /** Not connected (connecting, down, refused or off): views poll. */
  | 'polling';

export interface LiveConnectionDeps {
  /** Opens the stream: an authenticated fetch of `url`. */
  fetch: (url: string, init: RequestInit) => Promise<Response>;
  sleep: (ms: number, signal: AbortSignal) => Promise<void>;
  random?: () => number;
}

/** Hears every change of one topic (`subject` when the event names one). */
export type TopicListener = (subject: number | undefined) => void;

/**
 * The stream of one contest page, shared by every view of that contest:
 * views subscribe to topics, and the stream runs while any view listens.
 */
export class LiveConnection {
  private readonly listeners = new Map<string, Set<TopicListener>>();
  private readonly stateListeners = new Set<() => void>();
  private state: LiveState = 'polling';
  private lastEventId: string | null = null;
  private controller: AbortController | null = null;
  private readonly random: () => number;
  private readonly url: string;
  private readonly deps: LiveConnectionDeps;

  constructor(url: string, deps: LiveConnectionDeps) {
    this.url = url;
    this.deps = deps;
    this.random = deps.random ?? Math.random;
  }

  /** Whether views of this contest hear of changes now. */
  getState(): LiveState {
    return this.state;
  }

  /** Hear of state changes; returns the unsubscribe. */
  onState(listener: () => void): () => void {
    this.stateListeners.add(listener);
    return () => {
      this.stateListeners.delete(listener);
    };
  }

  /**
   * Hear every change of `topic`, and every `reset` (read everything
   * again). The stream starts with the first listener and stops with the
   * last. Returns the unsubscribe.
   */
  subscribe(topic: string, listener: TopicListener): () => void {
    let set = this.listeners.get(topic);
    if (!set) {
      set = new Set();
      this.listeners.set(topic, set);
    }
    set.add(listener);
    if (!this.controller) this.start();
    return () => {
      const current = this.listeners.get(topic);
      current?.delete(listener);
      if (current?.size === 0) this.listeners.delete(topic);
      if (this.listeners.size === 0) this.stop();
    };
  }

  private start(): void {
    const controller = new AbortController();
    this.controller = controller;
    void this.run(controller.signal);
  }

  private stop(): void {
    this.controller?.abort();
    this.controller = null;
    this.setState('polling');
  }

  private setState(state: LiveState): void {
    if (this.state === state) return;
    this.state = state;
    this.stateListeners.forEach((listener) => listener());
  }

  private notify(topic: string, subject: number | undefined): void {
    this.listeners.get(topic)?.forEach((listener) => listener(subject));
  }

  private notifyAll(): void {
    for (const set of this.listeners.values()) {
      set.forEach((listener) => listener(undefined));
    }
  }

  /** Connect, and reconnect, until stopped. */
  private async run(signal: AbortSignal): Promise<void> {
    let failures = 0;
    let lastError: unknown = null;
    while (!signal.aborted) {
      if (failures > 0) {
        await this.deps.sleep(
          nextPollDelay(LIVE_RETRY_MS, failures, {
            random: this.random,
            error: lastError,
          }),
          signal,
        );
        if (signal.aborted) return;
      }
      const outcome = await this.connectOnce(signal);
      if (signal.aborted) return;
      this.setState('polling');
      switch (outcome.kind) {
        case 'reauth':
          // The token that opened it expired: reconnect with a fresh one,
          // a moment apart from the pages whose tokens expired with it.
          failures = 0;
          await this.deps.sleep(Math.round(this.random() * 2_000), signal);
          break;
        case 'failed':
          if (outcome.final) return;
          failures += 1;
          lastError = outcome.error;
          break;
        default:
          outcome satisfies never;
      }
    }
  }

  private async connectOnce(
    signal: AbortSignal,
  ): Promise<
    { kind: 'reauth' } | { kind: 'failed'; error: unknown; final: boolean }
  > {
    const headers: Record<string, string> = { Accept: 'text/event-stream' };
    if (this.lastEventId) headers['Last-Event-ID'] = this.lastEventId;
    let response: Response;
    try {
      response = await this.deps.fetch(this.url, {
        headers,
        signal,
        cache: 'no-store',
      });
    } catch (error) {
      return { kind: 'failed', error, final: false };
    }
    if (!response.ok || !response.body) {
      const body: unknown = await response.json().catch(() => ({}));
      const error = RequestError.fromResponse(response, body);
      const kind = errorKind(error);
      // A contest the viewer may not see never gets a stream: poll.
      const final = kind === 'forbidden' || kind === 'notFound';
      return { kind: 'failed', error, final };
    }
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let buffer = '';
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        const { frames, rest } = parseFrames(buffer);
        buffer = rest;
        for (const frame of frames) {
          const end = this.handle(frame);
          if (end) return end;
        }
      }
    } catch (error) {
      return { kind: 'failed', error, final: false };
    } finally {
      reader.cancel().catch(() => {});
    }
    // The connection dropped (a proxy, the network): reconnect, replaying
    // what was missed.
    return { kind: 'failed', error: null, final: false };
  }

  /** Act on one event; returns how the stream ended, if it did. */
  private handle(
    frame: LiveFrame,
  ):
    | { kind: 'reauth' }
    | { kind: 'failed'; error: unknown; final: boolean }
    | null {
    switch (frame.event) {
      case 'ready': {
        this.setState('live');
        if (parseJson(frame.data)?.reset === true) this.notifyAll();
        return null;
      }
      case 'change': {
        if (frame.id) this.lastEventId = frame.id;
        const change = parseJson(frame.data);
        if (typeof change?.topic === 'string') {
          const subject =
            typeof change.subject === 'number' ? change.subject : undefined;
          this.notify(change.topic, subject);
        }
        return null;
      }
      case 'reset':
        this.notifyAll();
        return null;
      case 'reauth':
        return { kind: 'reauth' };
      case 'off':
        // Switched off while open: poll, and ask again as the server
        // asks a page to while off.
        return {
          kind: 'failed',
          error: RequestError.fromBody(
            503,
            { code: 'LIVE_UPDATES_OFF' },
            LIVE_OFF_RETRY_MS,
          ),
          final: false,
        };
      default:
        return null;
    }
  }
}

/** How long a stream switched off while open waits to ask again. */
export const LIVE_OFF_RETRY_MS = 600_000;

function parseJson(data: string): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(data);
    return typeof value === 'object' && value !== null
      ? (value as Record<string, unknown>)
      : null;
  } catch {
    return null;
  }
}
