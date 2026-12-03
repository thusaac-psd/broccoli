import { type QueryKey, useQueryClient } from '@tanstack/react-query';
import {
  use,
  useCallback,
  useEffect,
  useRef,
  useSyncExternalStore,
} from 'react';

import { ApiClientContext } from '../api/api-client-context.ts';
import { sleep, untilVisible } from '../utils/backoff.ts';
import { LiveConnection, type LiveState } from './connection.ts';

/**
 * How far apart in time, at most, the pages of one contest read a change
 * every contestant heard of together (a board, an announcement), so the
 * server is not asked by every seat in the same instant.
 */
export const LIVE_SPREAD_MS = 2_000;

const connections = new Map<string, LiveConnection>();

/** The stream of contest `contestId` at API `baseUrl`, shared by its views. */
function connectionFor(
  baseUrl: string,
  contestId: number,
  apiFetch: (url: string, init: RequestInit) => Promise<Response>,
): LiveConnection {
  const url = `${baseUrl.replace(/\/+$/, '')}/contests/${contestId}/events`;
  let connection = connections.get(url);
  if (!connection) {
    connection = new LiveConnection(url, { fetch: apiFetch, sleep });
    connections.set(url, connection);
  }
  return connection;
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

/**
 * Hear every change of `topic` in contest `contestId` (a host topic such as
 * `clarifications`, or a plugin's own as `<plugin_id>.<name>`), and every
 * time the page must read everything again. `onChange` runs spread and
 * throttled as `options` say, and only while the page is visible: a change
 * heard in a hidden tab runs once the tab is shown. Returns whether the page
 * hears of changes now; while it does not, poll at the usual pace
 * (`livePace`).
 */
export function useLiveTopic(
  contestId: number | null | undefined,
  topic: string,
  onChange: (subject: number | undefined) => void,
  {
    spreadMs = LIVE_SPREAD_MS,
    minIntervalMs = 0,
    minDelayMs = 0,
  }: LiveTopicOptions = {},
): boolean {
  const context = use(ApiClientContext);
  const latest = useRef(onChange);
  latest.current = onChange;
  const connection =
    context && contestId != null
      ? connectionFor(context.baseUrl, contestId, context.apiFetch)
      : null;

  useEffect(() => {
    if (!connection) return;
    const schedule = throttled((subject) => latest.current(subject), {
      spreadMs,
      minIntervalMs,
      minDelayMs,
    });
    const unsubscribe = connection.subscribe(topic, schedule.call);
    return () => {
      unsubscribe();
      schedule.cancel();
    };
  }, [connection, topic, spreadMs, minIntervalMs, minDelayMs]);

  return useConnectionLive(connection);
}

/** Whether `connection` hears of changes now, as React state. */
function useConnectionLive(connection: LiveConnection | null): boolean {
  const subscribeState = useCallback(
    (listener: () => void) => connection?.onState(listener) ?? (() => {}),
    [connection],
  );
  const state = useSyncExternalStore<LiveState>(
    subscribeState,
    () => connection?.getState() ?? 'polling',
    () => 'polling',
  );
  return state === 'live';
}

/**
 * Whether the pages of contest `contestId` hear of its changes now, without
 * listening to any topic: a view whose changes another view listens for
 * (the contest itself, refreshed by the contest layout) polls by it
 * (`livePace`). It never opens the stream itself.
 */
export function useLiveState(contestId: number | null | undefined): boolean {
  const context = use(ApiClientContext);
  const connection =
    context && contestId != null
      ? connectionFor(context.baseUrl, contestId, context.apiFetch)
      : null;
  return useConnectionLive(connection);
}

/**
 * `useLiveTopic` that reads the queries under `queryKey` again on every
 * change of `topic`. Returns whether the page hears of changes now.
 */
export function useLiveRefresh(
  contestId: number | null | undefined,
  topic: string,
  queryKey: QueryKey,
  options?: LiveTopicOptions,
): boolean {
  const queryClient = useQueryClient();
  const key = useRef(queryKey);
  key.current = queryKey;
  return useLiveTopic(
    contestId,
    topic,
    () => {
      void queryClient.invalidateQueries({ queryKey: key.current });
    },
    options,
  );
}

interface Throttled {
  call: (subject: number | undefined) => void;
  cancel: () => void;
}

/**
 * `run` at most once per `minIntervalMs`, each run delayed by `minDelayMs`
 * and up to `spreadMs` more, and until the page is visible; calls in between
 * are taken together (the latest subject wins, none when they disagree).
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
