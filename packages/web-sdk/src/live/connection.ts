import { errorKind, RequestError } from '../api/errors.ts';
import { nextPollDelay } from '../hooks/poll.ts';

// A tab's live stream (`GET /events`): the server says when something the
// page shows changed, and the page reads it again then instead of on a
// timer. Every event is a hint: a view that hears them still polls, slowly
// (`livePace`), and goes back to its usual pace whenever the stream is
// down, held back, refused or switched off.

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

/**
 * Why a channel's views poll at their usual pace, when they do:
 * - `connecting`: the stream has not opened yet.
 * - `reconnecting`: it was serving and dropped; it asks again soon.
 * - `down`: the server could not be reached or could not serve it.
 * - `buffered`: something between the page and the server holds the
 *   stream back (a proxy that buffers it), so it never opens in time.
 * - `off`: an admin turned live updates off.
 * - `refused`: the viewer may not hear this channel (not signed in, or a
 *   contest it may not read).
 * - `full`: the tab follows more contests than one stream joins
 *   (`MAX_JOINED_CONTESTS`); this one is left out.
 * - `hidden`: the tab is in the background.
 */
export type LiveReason =
  | 'connecting'
  | 'reconnecting'
  | 'down'
  | 'buffered'
  | 'off'
  | 'refused'
  | 'full'
  | 'hidden';

/** What a channel is doing, and why it polls when it does. */
export interface LiveStatus {
  state: LiveState;
  /** Set while `state` is `polling`. */
  reason?: LiveReason;
}

/**
 * Where a view's changes are heard: the site (outside any contest), or one
 * contest. Every channel of a tab rides one stream.
 */
export type LiveChannel = 'site' | `contest:${number}`;

/** The site's channel: admin lists, a submission outside any contest. */
export const SITE_CHANNEL: LiveChannel = 'site';

/** Contest `contestId`'s channel, or none while it is unknown. */
export function contestChannel(
  contestId: number | null | undefined,
): LiveChannel | null {
  return contestId != null && Number.isInteger(contestId) && contestId > 0
    ? `contest:${contestId}`
    : null;
}

/** The contest a channel names, if it names one. */
function contestOf(channel: LiveChannel): number | null {
  return channel === 'site' ? null : Number(channel.slice('contest:'.length));
}

/**
 * How long an opened stream may take to say `ready`. The server sends it at
 * once, so a stream still silent this long is held back on its way (a
 * proxy that buffers responses), and would never deliver an event in time.
 */
export const LIVE_READY_MS = 10_000;

/**
 * The wait before asking again for a stream that was held back: such a
 * path stays that way, so views poll and the stream is tried rarely.
 */
export const LIVE_BUFFERED_RETRY_MS = 120_000;

/** The most contests one stream joins (as the server allows). */
export const MAX_JOINED_CONTESTS = 4;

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
  /**
   * Listen to this one contest's own stream (`/contests/{id}/events`)
   * instead of the tab's: for a broadcast key, which reads one contest and
   * no site events.
   */
  contest?: number;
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

type Outcome =
  | { kind: 'reauth' }
  | { kind: 'failed'; error: unknown; final: boolean; reason: LiveReason };

/**
 * A tab's one live stream (`GET /events`), shared by every view of the tab,
 * as socket.io's namespaces share one socket: views subscribe to a topic on
 * a channel (the site, or a contest), and the stream runs while any view
 * listens and the tab is shown. It joins the contests views listen to, and
 * reconnects, missing nothing, when that set changes.
 */
export class LiveConnection {
  /** Listeners by channel, then topic. */
  private readonly listeners = new Map<
    LiveChannel,
    Map<string, Set<TopicListener>>
  >();
  private readonly stateListeners = new Set<() => void>();
  private state: LiveState = 'polling';
  private reason: LiveReason = 'connecting';
  /** The contests the open stream joined, as its `ready` said. */
  private joined = new Set<number>();
  /** The contests the stream that said `ready` had asked for. */
  private answered: number[] = [];
  /** The contests the open stream asked for. */
  private asked: number[] = [];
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
  /** Whether the stream was refused for good until a view subscribes. */
  private refused = false;
  private stopWatchingVisibility: (() => void) | null = null;
  private readonly random: () => number;
  private readonly silence: (ms: number, signal: AbortSignal) => Promise<void>;
  private readonly visibility: Visibility;
  private readonly baseUrl: string;
  private readonly deps: LiveConnectionDeps;

  /** `baseUrl` is the API's (`.../api/v1`); the stream is its `/events`. */
  constructor(baseUrl: string, deps: LiveConnectionDeps) {
    this.baseUrl = baseUrl.replace(/\/+$/, '');
    this.deps = deps;
    this.random = deps.random ?? Math.random;
    this.silence = deps.silence ?? deps.sleep;
    this.visibility = deps.visibility ?? documentVisibility();
  }

  /** Whether the stream is open (on any channel). */
  getState(): LiveState {
    return this.state;
  }

  /** Whether `channel`'s views hear of changes now, and why not if not. */
  getStatus(channel: LiveChannel): LiveStatus {
    if (this.state === 'live') {
      const contest = contestOf(channel);
      if (contest === null || this.joined.has(contest))
        return { state: 'live' };
      // Not joined: refused, left out of a full stream, or about to be
      // asked for.
      const reason: LiveReason = this.answered.includes(contest)
        ? 'refused'
        : this.listeners.has(channel) &&
            !this.wantedContests().includes(contest)
          ? 'full'
          : 'connecting';
      return { state: 'polling', reason };
    }
    return { state: 'polling', reason: this.reason };
  }

  /** Hear of state changes; returns the unsubscribe. */
  onState(listener: () => void): () => void {
    this.stateListeners.add(listener);
    return () => {
      this.stateListeners.delete(listener);
    };
  }

  /**
   * Hear every change of `topic` on `channel`, and every `reset` (read
   * everything again). The stream runs while anyone listens and the page is
   * shown. Returns the unsubscribe.
   */
  subscribe(
    channel: LiveChannel,
    topic: string,
    listener: TopicListener,
  ): () => void {
    let topics = this.listeners.get(channel);
    if (!topics) {
      topics = new Map();
      this.listeners.set(channel, topics);
    }
    let set = topics.get(topic);
    if (!set) {
      set = new Set();
      topics.set(topic, set);
    }
    set.add(listener);
    if (!this.stopWatchingVisibility) {
      this.stopWatchingVisibility = this.visibility.onChange(() =>
        this.follow(),
      );
    }
    // A view that subscribes asks again for a stream refused before.
    this.refused = false;
    this.followSoon();
    return () => {
      const byTopic = this.listeners.get(channel);
      const current = byTopic?.get(topic);
      current?.delete(listener);
      if (current?.size === 0) byTopic?.delete(topic);
      if (byTopic?.size === 0) this.listeners.delete(channel);
      if (this.listeners.size === 0) {
        this.stopWatchingVisibility?.();
        this.stopWatchingVisibility = null;
      }
      this.followSoon();
    };
  }

  private followPending = false;

  /**
   * `follow` once the views mounting or unmounting together are done: a
   * page that opens a contest's views at once asks for one stream joining
   * all of them, not one per view.
   */
  private followSoon(): void {
    if (this.followPending) return;
    this.followPending = true;
    queueMicrotask(() => {
      this.followPending = false;
      this.follow();
    });
  }

  /** The contests views listen to, as the stream asks for them. */
  private wantedContests(): number[] {
    if (this.deps.contest !== undefined) return [this.deps.contest];
    const contests: number[] = [];
    for (const channel of this.listeners.keys()) {
      const contest = contestOf(channel);
      if (contest !== null) contests.push(contest);
    }
    return contests.sort((a, b) => a - b).slice(0, MAX_JOINED_CONTESTS);
  }

  /**
   * Run the stream while anyone listens and the page is shown, asking for
   * the contests views listen to: a change in those reconnects.
   */
  private follow(): void {
    const shown = this.visibility.shown();
    const wanted = this.listeners.size > 0 && shown && !this.refused;
    if (!wanted) {
      if (this.controller) this.stop(shown ? this.reason : 'hidden');
      else if (!shown) this.setStatus('polling', 'hidden');
      else if (this.refused) this.setStatus('polling', 'refused');
      return;
    }
    const contests = this.wantedContests();
    if (!this.controller) {
      this.start(contests);
    } else if (contests.join(',') !== this.asked.join(',')) {
      // Joining or leaving a contest: the open stream stops, and the next
      // resumes from the last event heard, so nothing is missed.
      this.controller.abort();
      this.controller = null;
      this.resuming = true;
      this.start(contests);
    }
  }

  private start(contests: number[]): void {
    const controller = new AbortController();
    this.controller = controller;
    this.asked = contests;
    if (this.state !== 'live')
      this.setStatus(
        'polling',
        this.reason === 'hidden' ? 'connecting' : this.reason,
      );
    void this.run(controller.signal);
  }

  private stop(reason: LiveReason): void {
    this.controller?.abort();
    this.controller = null;
    this.setStatus('polling', reason);
  }

  private setStatus(state: LiveState, reason: LiveReason): void {
    if (this.state === state && (state === 'live' || this.reason === reason)) {
      return;
    }
    this.state = state;
    this.reason = reason;
    this.stateListeners.forEach((listener) => listener());
  }

  /** Record the contests joined; a live stream's views hear the change. */
  private setJoined(contests: number[]): void {
    const changed =
      contests.length !== this.joined.size ||
      contests.some((contest) => !this.joined.has(contest));
    this.joined = new Set(contests);
    if (changed && this.state === 'live') {
      this.stateListeners.forEach((listener) => listener());
    }
  }

  private notify(
    channel: LiveChannel,
    topic: string,
    subject: number | undefined,
  ): void {
    this.listeners
      .get(channel)
      ?.get(topic)
      ?.forEach((listener) => listener(subject));
  }

  private notifyAll(): void {
    for (const topics of this.listeners.values()) {
      for (const set of topics.values()) {
        set.forEach((listener) => listener(undefined));
      }
    }
  }

  private url(): string {
    if (this.deps.contest !== undefined) {
      return `${this.baseUrl}/contests/${this.deps.contest}/events`;
    }
    const query = this.asked.length ? `?contests=${this.asked.join(',')}` : '';
    return `${this.baseUrl}/events${query}`;
  }

  /** Connect, and reconnect, until stopped. */
  private async run(signal: AbortSignal): Promise<void> {
    let failures = 0;
    let lastError: unknown = null;
    let pace = LIVE_RETRY_MS;
    while (!signal.aborted) {
      if (failures > 0) {
        await this.deps.sleep(
          nextPollDelay(pace, failures, {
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
      // A connection that was serving counts no failure before it.
      if (this.heardReady) failures = 0;
      switch (outcome.kind) {
        case 'reauth':
          // The token that opened it expired, or its server is going
          // away: reconnect with a fresh one, a moment apart from the pages
          // whose tokens expired with it.
          this.setStatus('polling', 'reconnecting');
          failures = 0;
          await this.deps.sleep(Math.round(this.random() * 2_000), signal);
          break;
        case 'failed':
          this.triedBefore = true;
          this.setStatus(
            'polling',
            this.heardReady && outcome.reason === 'down'
              ? 'reconnecting'
              : outcome.reason,
          );
          if (outcome.final) {
            // Refused for good: a view that subscribes later asks again.
            this.refused = true;
            if (this.controller?.signal === signal) this.controller = null;
            return;
          }
          failures += 1;
          lastError = outcome.error;
          pace =
            outcome.reason === 'buffered'
              ? LIVE_BUFFERED_RETRY_MS
              : LIVE_RETRY_MS;
          break;
        default:
          outcome satisfies never;
      }
    }
  }

  private async connectOnce(signal: AbortSignal): Promise<Outcome> {
    const headers: Record<string, string> = { Accept: 'text/event-stream' };
    if (this.lastEventId) headers['Last-Event-ID'] = this.lastEventId;
    // A first stream opened after failed tries is resuming too: its views
    // loaded before them, and polled since.
    this.resuming =
      this.resuming || this.lastEventId !== null || this.triedBefore;
    // The `ready` deadline runs from the request: a path that holds back
    // the response's headers, not only its body, never opens either.
    const attempt = new AbortController();
    const abortAttempt = () => attempt.abort();
    signal.addEventListener('abort', abortAttempt);
    try {
      const deadline = this.silence(LIVE_READY_MS, attempt.signal).then(
        () => 'silent' as const,
      );
      return await this.attempt(headers, attempt.signal, signal, deadline);
    } finally {
      attempt.abort();
      signal.removeEventListener('abort', abortAttempt);
    }
  }

  /**
   * One request of the stream, until it ends. `deadline` resolves once the
   * stream has had long enough to say `ready`; `request` aborts the request
   * alone, `signal` the whole stream.
   */
  private async attempt(
    headers: Record<string, string>,
    request: AbortSignal,
    signal: AbortSignal,
    deadline: Promise<'silent'>,
  ): Promise<Outcome> {
    const heldBack: Outcome = {
      kind: 'failed',
      error: null,
      final: false,
      reason: 'buffered',
    };
    let response: Response;
    try {
      const answer = await Promise.race([
        this.deps.fetch(this.url(), {
          headers,
          signal: request,
          cache: 'no-store',
        }),
        deadline,
      ]);
      if (answer === 'silent') return heldBack;
      response = answer;
    } catch (error) {
      return { kind: 'failed', error, final: false, reason: 'down' };
    }
    if (!response.ok || !response.body) {
      const body: unknown = await response.json().catch(() => ({}));
      const error = RequestError.fromResponse(response, body);
      const kind = errorKind(error);
      // A viewer with no session at all (`TOKEN_MISSING`), such as a
      // spectator's public ranking, never gets a stream: asking again would
      // only be refused again. A session that lapsed (`TOKEN_INVALID`)
      // keeps asking, so the stream comes back once its viewer signs in
      // again.
      const final =
        kind === 'forbidden' ||
        kind === 'notFound' ||
        error.code === 'TOKEN_MISSING';
      const reason: LiveReason = final
        ? 'refused'
        : error.code === 'LIVE_UPDATES_OFF'
          ? 'off'
          : 'down';
      return { kind: 'failed', error, final, reason };
    }
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let buffer = '';
    try {
      for (;;) {
        const quiet = new AbortController();
        const abortQuiet = () => quiet.abort();
        signal.addEventListener('abort', abortQuiet);
        // Until `ready`, the deadline set at the request: a stream held
        // back on its way never opens, and its views must not wait on it.
        const read = await Promise.race([
          reader.read(),
          this.heardReady
            ? this.silence(LIVE_IDLE_MS, quiet.signal).then(
                () => 'silent' as const,
              )
            : deadline,
        ]).finally(() => {
          quiet.abort();
          signal.removeEventListener('abort', abortQuiet);
        });
        if (read === 'silent') {
          if (signal.aborted) break;
          return {
            kind: 'failed',
            error: null,
            final: false,
            reason: this.heardReady ? 'down' : 'buffered',
          };
        }
        const { value, done } = read;
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        const { frames, rest } = parseFrames(buffer);
        buffer = rest;
        for (const frame of frames) {
          // A stream stopped (left, hidden, rejoined) hands nothing more on:
          // its successor owns the shared state now.
          if (signal.aborted) break;
          const end = this.handle(frame);
          if (end) return end;
        }
      }
    } catch (error) {
      return { kind: 'failed', error, final: false, reason: 'down' };
    } finally {
      reader.cancel().catch(() => {});
    }
    // The connection dropped (a proxy, the network): reconnect, replaying
    // what was missed.
    return { kind: 'failed', error: null, final: false, reason: 'down' };
  }

  /** Act on one event; returns how the stream ended, if it did. */
  private handle(frame: LiveFrame): Outcome | null {
    switch (frame.event) {
      case 'ready': {
        if (frame.id) this.lastEventId = frame.id;
        this.heardReady = true;
        const ready = parseJson(frame.data);
        const contests = Array.isArray(ready?.contests)
          ? ready.contests.filter((c): c is number => typeof c === 'number')
          : [];
        this.answered = this.asked;
        this.setJoined(contests);
        this.setStatus('live', 'connecting');
        // A first stream opens as its views load: they have what it would
        // tell them, and the slow poll catches the moment in between.
        if (this.resuming && ready?.reset === true) this.notifyAll();
        this.resuming = false;
        return null;
      }
      case 'change': {
        if (frame.id) this.lastEventId = frame.id;
        const change = parseJson(frame.data);
        if (typeof change?.topic === 'string') {
          const subject =
            typeof change.subject === 'number' ? change.subject : undefined;
          const channel =
            typeof change.contest === 'number'
              ? contestChannel(change.contest)
              : SITE_CHANNEL;
          if (channel) this.notify(channel, change.topic, subject);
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
          reason: 'off',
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
