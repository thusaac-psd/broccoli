import {
  type QueryKey,
  useQuery,
  useQueryClient,
  type UseQueryOptions,
  type UseQueryResult,
} from '@tanstack/react-query';
import {
  use,
  useCallback,
  useEffect,
  useRef,
  useSyncExternalStore,
} from 'react';

import { ApiClientContext } from '../api/api-client-context.ts';
import { pollInterval } from '../hooks/poll.ts';
import { sleep, untilVisible } from '../utils/backoff.ts';
import {
  type LiveChannel,
  LiveConnection,
  type LiveStatus,
} from './connection.ts';
import { LIVE_POLL_FACTOR } from './pace.ts';
import { heardRead, type Topic } from './reads.ts';

/**
 * How far apart in time, at most, the pages of one contest read a change
 * every contestant heard of together (a board, an announcement), so the
 * server is not asked by every seat in the same instant.
 */
export const LIVE_SPREAD_MS = 2_000;

const connections = new Map<string, LiveConnection>();

/** The tab's one stream at API `baseUrl`, shared by every view. */
function connectionFor(
  baseUrl: string,
  apiFetch: (url: string, init: RequestInit) => Promise<Response>,
): LiveConnection {
  let connection = connections.get(baseUrl);
  if (!connection) {
    connection = new LiveConnection(baseUrl, { fetch: apiFetch, sleep });
    connections.set(baseUrl, connection);
  }
  return connection;
}

/** The tab's stream, or none outside an API client (a test, a story). */
function useConnection(): LiveConnection | null {
  const context = use(ApiClientContext);
  return context ? connectionFor(context.baseUrl, context.apiFetch) : null;
}

export interface LiveTopicOptions {
  /**
   * Spread the reads of one change over up to this long (`LIVE_SPREAD_MS`
   * by default; 0 for a change only this viewer hears, such as its own
   * submission).
   */
  spreadMs?: number;
  /**
   * The shortest gap between two calls: changes in between are taken
   * together by the next one (0 by default).
   */
  minIntervalMs?: number;
  /**
   * The least wait before a call (0 by default): for a read the server
   * caches for a moment, such as a plugin's shared board, longer than that
   * cache holds an answer, so the read sees the change.
   */
  minDelayMs?: number;
}

const NOT_LIVE: LiveStatus = { state: 'polling', reason: 'connecting' };

/**
 * Whether `channel`'s views hear of changes now, and why they poll when
 * they do. It never opens the stream itself: a view that listens does.
 * Without a channel (a contest not known yet), connecting.
 */
export function useLiveStatus(channel: LiveChannel | null): LiveStatus {
  const connection = useConnection();
  const subscribe = useCallback(
    (listener: () => void) => connection?.onState(listener) ?? (() => {}),
    [connection],
  );
  // The snapshot must be the same object while nothing changed.
  const last = useRef<LiveStatus>(NOT_LIVE);
  const read = () => {
    const next =
      connection && channel ? connection.getStatus(channel) : NOT_LIVE;
    if (
      next.state !== last.current.state ||
      next.reason !== last.current.reason
    ) {
      last.current = next;
    }
    return last.current;
  };
  return useSyncExternalStore(subscribe, read, () => NOT_LIVE);
}

/**
 * Hear every change of any of `topics` on `channel` (a host topic such as
 * `clarifications`, or a plugin's own as `<plugin_id>.<name>`), and every
 * time the page must read everything again. `onChange` runs spread and
 * throttled as `options` say, and only while the page is visible: a change
 * heard in a hidden tab runs once the tab is shown. Returns whether the
 * channel hears of changes now; while it does not, poll at the usual pace
 * (`livePace`). Most views read a query: use `useLiveQuery` instead.
 */
export function useLiveTopic(
  channel: LiveChannel | null,
  topics: Topic | readonly Topic[],
  onChange: (subject: number | undefined) => void,
  {
    spreadMs = LIVE_SPREAD_MS,
    minIntervalMs = 0,
    minDelayMs = 0,
  }: LiveTopicOptions = {},
): boolean {
  const connection = useConnection();
  const latest = useRef(onChange);
  latest.current = onChange;
  const topicList = typeof topics === 'string' ? [topics] : topics;
  const topicKey = topicList.join('\n');

  useEffect(() => {
    if (!connection || !channel) return;
    const schedule = throttled((subject) => latest.current(subject), {
      spreadMs,
      minIntervalMs,
      minDelayMs,
    });
    const unsubscribes = topicKey
      .split('\n')
      .filter(Boolean)
      .map((topic) => connection.subscribe(channel, topic, schedule.call));
    return () => {
      unsubscribes.forEach((unsubscribe) => unsubscribe());
      schedule.cancel();
    };
  }, [connection, channel, topicKey, spreadMs, minIntervalMs, minDelayMs]);

  return useLiveStatus(channel).state === 'live';
}

/** Where a query's changes are heard. */
export interface LiveSource extends LiveTopicOptions {
  /** The channel (`contestChannel(id)`, `SITE_CHANNEL`); none while unknown. */
  channel: LiveChannel | null;
  /**
   * The topics that change what the query reads: by default those its line
   * of the map names (`Reads`, `heardOn`), read again with every page and
   * filter of the same records.
   */
  topics?: Topic | readonly Topic[];
  /**
   * Which events concern this query, by the subject they name (an event
   * that names none always does). All by default.
   */
  subject?: (subject: number) => boolean;
  /**
   * The queries an event reads again (by prefix, as `invalidateQueries`):
   * the query's own key by default when `topics` is given; a shorter one also reads the other
   * pages of a paged list.
   */
  invalidates?: QueryKey;
  /**
   * The pace while the channel is live, from the usual one (the usual
   * pace times `LIVE_POLL_FACTOR` by default), a safety net for a lost
   * event. `null` keeps the pace as it is: for a pace that already reads
   * whether the channel is live (its second argument), or that follows
   * what moves with time rather than with events (a contest's start, a
   * judgement's progress).
   */
  livePace?: ((pace: number) => number | false) | null;
}

/**
 * Data that changes with time rather than with events the server can name
 * (a queue's depth, workers' heartbeats, a log tail): it polls at its pace
 * always. `pollOnly` says why, for the reader.
 */
export interface PollOnly {
  pollOnly: string;
}

/**
 * The pace of a query: a number of ms, `false` to stop, or by its data and
 * whether its channel is live.
 */
export type LivePace<T> =
  | number
  | false
  | ((data: T | undefined, live: boolean) => number | false);

export type LiveQueryOptions<
  TQueryFnData,
  TError,
  TData,
  TQueryKey extends QueryKey,
> = Omit<
  UseQueryOptions<TQueryFnData, TError, TData, TQueryKey>,
  'refetchInterval'
> & {
  /** How often to read while the channel is not live (or always, `pollOnly`). */
  pace: LivePace<TQueryFnData>;
  /** Where its changes are heard, or why it only polls. */
  live: LiveSource | PollOnly;
  /** Not found may only mean not yet: see `PollIntervalOptions.opensLater`. */
  opensLater?: boolean;
};

/**
 * The one way a view reads data that changes. Live by default: it reads
 * again when the server says one of its topics changed (spread over the
 * seats that heard it together), and polls only slowly meanwhile, at its
 * usual pace while the tab's stream is connecting, down, held back by a
 * proxy, refused or off. Polls go through `pollInterval` (spread, backed
 * off on failure, stopped on 403 and 404). Show the channel's state with
 * `LiveIndicator`.
 */
export function useLiveQuery<
  TQueryFnData = unknown,
  TError = Error,
  TData = TQueryFnData,
  TQueryKey extends QueryKey = QueryKey,
>(
  options: LiveQueryOptions<TQueryFnData, TError, TData, TQueryKey>,
): UseQueryResult<TData, TError> {
  const { pace, live: source, opensLater, ...query } = options;
  const queryClient = useQueryClient();
  const connection = useConnection();
  const heard = 'pollOnly' in source ? null : source;
  const enabled = query.enabled !== false;
  const channel = heard && enabled ? heard.channel : null;
  const mapped =
    heard && !heard.topics ? heardRead(queryClient, query.queryKey) : null;
  if (heard && !heard.topics && !mapped) {
    throw new Error(
      `No read declares where ${JSON.stringify(query.queryKey[0])} is heard: ` +
        'give its line `heardOn`, or this view its `topics`',
    );
  }
  const invalidates =
    heard?.invalidates ?? mapped?.invalidates ?? query.queryKey;
  const topics = [heard?.topics ?? mapped?.topics ?? []].flat().join('\n');
  const accepts = useRef(heard?.subject);
  accepts.current = heard?.subject;
  const spreadMs = heard?.spreadMs;
  const minIntervalMs = heard?.minIntervalMs;
  const minDelayMs = heard?.minDelayMs;
  // Names the key in the subscription's own name only: read back from JSON it
  // would match no query, since an id not set there comes back as null.
  const invalidatesKey = JSON.stringify(invalidates);
  const reread = useRef(invalidates);
  reread.current = invalidates;

  useEffect(() => {
    if (!connection || !channel || !topics) return;
    const queryKey = reread.current;
    return joinInvalidation(
      connection,
      // Views that pace their reads differently share no subscription.
      `${channel}\n${topics}\n${invalidatesKey}\n${spreadMs}/${minIntervalMs}/${minDelayMs}`,
      () => ({
        channel,
        topics: topics.split('\n'),
        options: { spreadMs, minIntervalMs, minDelayMs },
        invalidate: () => void queryClient.invalidateQueries({ queryKey }),
      }),
      (subject) => accepts.current?.(subject) ?? true,
    );
  }, [
    connection,
    queryClient,
    channel,
    topics,
    invalidatesKey,
    spreadMs,
    minIntervalMs,
    minDelayMs,
  ]);
  const live = useLiveStatus(channel).state === 'live';
  const slower =
    heard?.livePace === null ? null : (heard?.livePace ?? defaultLivePace);

  return useQuery({
    ...query,
    refetchInterval: pollInterval<TQueryFnData>(
      (data) => liveQueryPace(pace, data, heard ? live : null, slower),
      { opensLater },
    ),
  });
}

interface SharedInvalidation {
  /** Each view's filter on the subject an event names. */
  accepts: Set<(subject: number) => boolean>;
  stop: () => void;
}

/** Each connection's shared invalidations, by key. */
const invalidations = new WeakMap<
  LiveConnection,
  Map<string, SharedInvalidation>
>();

/**
 * Join the one subscription that reads the queries under one key again on
 * its topics, opening it for the first view: every view of a shared query
 * (a contest every page of it shows) reads once per change, not once per
 * view, and at one spread moment. The views' subject filters are joined:
 * an event any of them accepts reads the queries again. `key` names the
 * channel, topics, queries and throttle options alike, since the first view
 * to join sets them for all. Returns the leave.
 */
export function joinInvalidation(
  connection: LiveConnection,
  key: string,
  open: () => {
    channel: LiveChannel;
    topics: readonly string[];
    options: LiveTopicOptions;
    invalidate: () => void;
  },
  accept: (subject: number) => boolean,
  schedule: typeof throttled = throttled,
): () => void {
  let byKey = invalidations.get(connection);
  if (!byKey) {
    byKey = new Map();
    invalidations.set(connection, byKey);
  }
  const table = byKey;
  let shared = table.get(key);
  if (!shared) {
    const { channel, topics, options, invalidate } = open();
    const accepts = new Set<(subject: number) => boolean>();
    const throttle = schedule((subject) => {
      if (subject !== undefined && ![...accepts].some((a) => a(subject))) {
        return;
      }
      invalidate();
    }, options);
    const unsubscribes = topics.map((topic) =>
      connection.subscribe(channel, topic, throttle.call),
    );
    shared = {
      accepts,
      stop: () => {
        unsubscribes.forEach((unsubscribe) => unsubscribe());
        throttle.cancel();
      },
    };
    table.set(key, shared);
  }
  const joined = shared;
  joined.accepts.add(accept);
  return () => {
    joined.accepts.delete(accept);
    // Stopped only once no view joins again in the same render: a view that
    // remounts keeps the subscription, and the read a change already asked
    // for.
    queueMicrotask(() => {
      if (joined.accepts.size > 0 || table.get(key) !== joined) return;
      joined.stop();
      table.delete(key);
    });
  };
}

/**
 * The poll pace of a live query for `data`: its pace, slowed by `slower`
 * while `live` is true; `live` is `null` for a query that only polls.
 */
export function liveQueryPace<T>(
  pace: LivePace<T>,
  data: T | undefined,
  live: boolean | null,
  slower: ((pace: number) => number | false) | null = defaultLivePace,
): number | false {
  const every = typeof pace === 'function' ? pace(data, live === true) : pace;
  if (every === false || !live || slower === null) return every;
  return slower(every);
}

function defaultLivePace(pace: number): number {
  return pace * LIVE_POLL_FACTOR;
}

interface Throttled {
  call: (subject: number | undefined) => void;
  cancel: () => void;
}

/**
 * `run` at most once per `minIntervalMs`, each run delayed by `minDelayMs`
 * and up to `spreadMs` more, and until the page is visible; calls in between
 * are taken together (the latest subject wins, none when they disagree).
 * A `reset` reaches every view this way too, so after a server restart the
 * seats that reconnect together read again spread, never at once.
 */
export function throttled(
  run: (subject: number | undefined) => void,
  {
    spreadMs = LIVE_SPREAD_MS,
    minIntervalMs = 0,
    minDelayMs = 0,
  }: LiveTopicOptions,
  {
    random = Math.random,
    now = () => performance.now(),
    wait = (ms: number, signal: AbortSignal) => sleep(ms, signal),
    visible = (signal: AbortSignal) => untilVisible(signal),
  } = {},
): Throttled {
  const controller = new AbortController();
  let pending: { subject: number | undefined } | null = null;
  let lastRun = -Infinity;
  const call = (subject: number | undefined) => {
    if (pending) {
      if (pending.subject !== subject) pending.subject = undefined;
      return;
    }
    pending = { subject };
    const delay = Math.max(
      minDelayMs + Math.round(random() * spreadMs),
      lastRun + minIntervalMs - now(),
    );
    void (async () => {
      await wait(Math.max(0, delay), controller.signal);
      await visible(controller.signal);
      if (controller.signal.aborted || !pending) return;
      const { subject: latestSubject } = pending;
      pending = null;
      lastRun = now();
      run(latestSubject);
    })();
  };
  return { call, cancel: () => controller.abort() };
}
