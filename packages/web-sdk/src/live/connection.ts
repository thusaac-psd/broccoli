import { errorKind, RequestError } from '../api/errors.ts';
import { nextPollDelay } from '../hooks/poll.ts';

// One contest page's live stream (`GET /contests/{id}/events`): the server
// says when something the page shows changed, and the page reads it again
// then instead of on a timer. Every event is a hint: a view that hears them
// still polls, slowly (`livePace`), and goes back to its usual pace whenever
// the stream is down, refused or switched off.

/** The first wait before asking for a stream again after it failed. */
export const LIVE_RETRY_MS = 2_000;

/**
 * How long a stream may send nothing before the page counts it dead and
 * asks again: the server sends a comment every 15 seconds, so silence this
 * long means a connection lost without a close (a host gone, a NAT that
 * forgot it).
 */
export const LIVE_IDLE_MS = 45_000;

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
  /**
   * Resolves once a stream has been silent `ms` long, unless `signal`
   * aborts first (`sleep` by default).
   */
  silence?: (ms: number, signal: AbortSignal) => Promise<void>;
  /**
   * Whether the page is shown, and hearing when that changes (the
   * document's visibility by default, always shown without a document). A
   * hidden page holds no stream, so a browser's few connections per server
   * are not all taken by tabs in the background.
   */
  visibility?: Visibility;
}

/** Whether the page is shown, and when that changes. */
export interface Visibility {
  shown: () => boolean;
  /** Hear every change; returns the unsubscribe. */
  onChange: (listener: () => void) => () => void;
}

/** The document's visibility, or always shown where there is none. */
export function documentVisibility(): Visibility {
  if (typeof document === 'undefined') {
    return { shown: () => true, onChange: () => () => {} };
  }
  return {
    shown: () => document.visibilityState !== 'hidden',
    onChange: (listener) => {
      document.addEventListener('visibilitychange', listener);
      return () => document.removeEventListener('visibilitychange', listener);
    },
  };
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
  /** Whether the current connection reached `ready`. */
  private heardReady = false;
  /**
   * Whether the current connection resumes an earlier one (it named the
   * last event heard, or follows a failed try): only then can views have
   * missed something.
   */
  private resuming = false;
  /** Whether a connection has failed before, so the next one resumes. */
  private triedBefore = false;
  private stopWatchingVisibility: (() => void) | null = null;
  private readonly random: () => number;
  private readonly silence: (ms: number, signal: AbortSignal) => Promise<void>;
  private readonly visibility: Visibility;
  private readonly url: string;
  private readonly deps: LiveConnectionDeps;

  constructor(url: string, deps: LiveConnectionDeps) {
    this.url = url;
    this.deps = deps;
    this.random = deps.random ?? Math.random;
    this.silence = deps.silence ?? deps.sleep;
    this.visibility = deps.visibility ?? documentVisibility();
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
   * again). The stream runs while anyone listens and the page is shown.
   * Returns the unsubscribe.
   */
  subscribe(topic: string, listener: TopicListener): () => void {
    let set = this.listeners.get(topic);
    if (!set) {
      set = new Set();
      this.listeners.set(topic, set);
    }
    set.add(listener);
    if (!this.stopWatchingVisibility) {
      this.stopWatchingVisibility = this.visibility.onChange(() =>
        this.follow(),
      );
    }
    this.follow();
    return () => {
      const current = this.listeners.get(topic);
      current?.delete(listener);
      if (current?.size === 0) this.listeners.delete(topic);
      if (this.listeners.size === 0) {
        this.stopWatchingVisibility?.();
        this.stopWatchingVisibility = null;
      }
      this.follow();
    };
  }

  /** Run the stream while anyone listens and the page is shown. */
  private follow(): void {
    const wanted = this.listeners.size > 0 && this.visibility.shown();
    if (wanted && !this.controller) this.start();
    if (!wanted && this.controller) this.stop();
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
      this.heardReady = false;
      const outcome = await this.connectOnce(signal);
      if (signal.aborted) return;
      this.setState('polling');
      // A connection that was serving counts no failure before it.
      if (this.heardReady) failures = 0;
      switch (outcome.kind) {
        case 'reauth':
          // The token that opened it expired: reconnect with a fresh one,
          // a moment apart from the pages whose tokens expired with it.
          failures = 0;
          await this.deps.sleep(Math.round(this.random() * 2_000), signal);
          break;
        case 'failed':
          this.triedBefore = true;
          if (outcome.final) {
            // Refused for good: a view that subscribes later asks again.
            if (this.controller?.signal === signal) this.controller = null;
            return;
          }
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
    // A first stream opened after failed tries is resuming too: its views
    // loaded before them, and polled since.
    this.resuming = this.lastEventId !== null || this.triedBefore;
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
      // A contest the viewer may not see never gets a stream: poll. Nor
      // does a page with no session at all (`TOKEN_MISSING`), such as a
      // spectator's public ranking: asking again would only be refused
      // again. A session that lapsed (`TOKEN_INVALID`) keeps asking, so the
      // stream comes back once its viewer signs in again.
      const final =
        kind === 'forbidden' ||
        kind === 'notFound' ||
        error.code === 'TOKEN_MISSING';
      return { kind: 'failed', error, final };
    }
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let buffer = '';
    try {
      for (;;) {
        const quiet = new AbortController();
        const abortQuiet = () => quiet.abort();
        signal.addEventListener('abort', abortQuiet);
        const read = await Promise.race([
          reader.read(),
          this.silence(LIVE_IDLE_MS, quiet.signal).then(
            () => 'silent' as const,
          ),
        ]).finally(() => {
          quiet.abort();
          signal.removeEventListener('abort', abortQuiet);
        });
        if (read === 'silent') {
          if (signal.aborted) break;
          return { kind: 'failed', error: null, final: false };
        }
        const { value, done } = read;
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
        if (frame.id) this.lastEventId = frame.id;
        this.heardReady = true;
        this.setState('live');
        // A first stream opens as its views load: they have what it would
        // tell them, and the slow poll catches the moment in between.
        if (this.resuming && parseJson(frame.data)?.reset === true) {
          this.notifyAll();
        }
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
