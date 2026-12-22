import {
  errorKind,
  parseApiError,
  toRequestError,
  useApiClient,
  usePluginApi,
} from '@broccoli/web-sdk/api';
import { useCallback, useMemo, useRef } from 'react';

import type {
  AutoNote,
  Capture,
  Crib,
  Danmaku,
  FeedSettings,
  PlaybackGrant,
  Recording,
  RecordingMode,
  RelayStatus,
  SeatsApplied,
  Shot,
  Show,
} from '../feed/types.ts';
import type { SlateSummary } from '../slate/model.ts';
import type { Served } from '../suggestions/suggestions.ts';
import type { LogExport } from './log-csv.ts';
import type { Source } from './model.ts';

/** The server's refusal of a move made on an older show than the current. */
const SHOW_CHANGED = 'studio.SHOW_CHANGED';

const ROUTES = '/api/plugins/studio/contests';

/** A move the console makes on the show. */
export type Move =
  | { kind: 'preview'; shot: Shot }
  | { kind: 'take' }
  | { kind: 'undo' }
  | { kind: 'hold'; held: boolean }
  | { kind: 'pin'; run: number | null }
  | { kind: 'update-slate'; slate: number }
  | { kind: 'auto-on' }
  | { kind: 'auto-off' }
  | { kind: 'auto-pause'; paused: boolean }
  | { kind: 'chat-preview'; msgId: string }
  | { kind: 'chat-off' };

/** The route a move posts to, and its body. */
function movePath(version: number, mv: Move): [string, object] {
  switch (mv.kind) {
    case 'preview':
      return ['preview', { version, shot: mv.shot }];
    case 'hold':
      return ['hold', { version, held: mv.held }];
    case 'pin':
      return ['pin', { version, run: mv.run }];
    case 'update-slate':
      return [`slates/${mv.slate}/update-on-air`, { version }];
    case 'take':
    case 'undo':
      return [mv.kind, { version }];
    case 'auto-on':
      return ['auto/on', { version }];
    case 'auto-off':
      return ['auto/off', { version }];
    case 'auto-pause':
      return ['auto/pause', { version, paused: mv.paused }];
    case 'chat-preview':
      return ['danmaku/preview', { version, msg_id: mv.msgId }];
    case 'chat-off':
      return ['danmaku/off', { version }];
    default:
      return mv satisfies never;
  }
}

/**
 * Why a move did not go: `changed`, another move came first; `refused`, the
 * server will not make it however often it is asked; `unanswered`, no
 * answer or a server too busy for one, so it may go next time.
 */
export type MoveFailure = 'changed' | 'refused' | 'unanswered';

export function moveFailure(error: unknown): MoveFailure {
  if (parseApiError(error)?.code === SHOW_CHANGED) return 'changed';
  switch (errorKind(error)) {
    case 'forbidden':
    case 'notFound':
    case 'conflict':
    case 'invalid':
      return 'refused';
    case 'network':
    case 'temporary':
    case 'unauthenticated':
    case 'rateLimited':
    case 'server':
      return 'unanswered';
  }
}

/** A move's outcome: the show after it, or `unknown` when the answer was lost. */
export type Moved = { show: Show } | { unknown: true };

/** The answer to what a console looks at: with on-demand feeds off, only
    `on: false`. */
export type Looking =
  | { on: false }
  | { on: true; repeat_secs: number; warm: unknown[] };

/**
 * The studio's routes for one contest, as the signed-in director: the
 * moves, the show as staff read it, and its log.
 */
export function useStudioApi(contestId: number) {
  const api = usePluginApi('studio');
  return useMemo(() => {
    const base = `${ROUTES}/${contestId}`;
    const move = async (version: number, mv: Move): Promise<Moved> => {
      const [path, body] = movePath(version, mv);
      const result = await api.post<Show>(`${base}/${path}`, body);
      if (result.settled && result.data) return { show: result.data };
      return { unknown: true };
    };
    const send = async <T>(
      method: 'POST' | 'PUT',
      path: string,
      body?: unknown,
    ): Promise<T> => {
      const response = await api.fetch(path, {
        method,
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body ?? {}),
      });
      if (!response.ok) throw await toRequestError(response);
      return (await response.json()) as T;
    };
    return {
      move,
      show: () => api.get<Show>(`${base}/show`),
      log: (limit = 50) =>
        api.get<{ entries: LogEntry[] }>(`${base}/log?limit=${limit}`),
      /** The whole log, oldest first, for its CSV file. */
      logExport: () => api.get<LogExport>(`${base}/log/export`),
      crib: () => api.get<Crib>(`${base}/crib`),
      /** The director's suggestions, as studio serves them to staff. */
      suggestions: () => api.get<Served>(`${base}/suggestions`),
      presets: () => api.get<Presets>(`${base}/presets`),
      /** The contest's slates, as the console lists them. */
      slates: () =>
        api.get<{ slates: SlateSummary[]; max: number }>(`${base}/slates`),
      /**
       * Makes one change to the desk's presets, read as `from`, and answers
       * them as saved. When another console saved since, the change is made
       * to its list, so neither drops what the other added.
       */
      editPresets: async (
        from: Presets,
        edit: PresetsEdit,
      ): Promise<Presets> => {
        let presets = from;
        for (let tries = 1; ; tries += 1) {
          const response = await api.fetch(`${base}/presets`, {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify(edit(presets)),
          });
          if (response.ok) return (await response.json()) as Presets;
          const error = await toRequestError(response);
          const changed =
            error.status === 409 && error.code.endsWith('PRESETS_CHANGED');
          if (!changed || tries === PRESET_TRIES) throw error;
          presets = await api.get<Presets>(`${base}/presets`);
        }
      },
      feeds: () => api.get<FeedSettings>(`${base}/feeds`),
      /** The relay and every team's feeds. */
      relayFeeds: () => api.get<RelayStatus>(`${base}/relay/feeds`),
      /** Sets the relay team feeds play from; null takes them off. */
      saveFeeds: async (feeds: {
        relay_url: string | null;
      }): Promise<FeedSettings> => {
        const response = await api.fetch(`${base}/feeds`, {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(feeds),
        });
        if (!response.ok) throw await toRequestError(response);
        return (await response.json()) as FeedSettings;
      },
      /** Lets team screens on air while results are hidden, or stops it. */
      setScreensWhileHeld: (on: boolean) =>
        send<FeedSettings>('PUT', `${base}/feeds/screens-while-held`, { on }),
      /** The contest's capture machines, its code and its teams. */
      capture: () => api.get<Capture>(`${base}/capture`),
      makeCaptureCode: () => send<Capture>('POST', `${base}/capture/code`),
      revokeCaptureCode: () =>
        send<Capture>('POST', `${base}/capture/code/revoke`),
      /** Stops or resumes capture on every machine. */
      setCapturePaused: (paused: boolean) =>
        send<Capture>('PUT', `${base}/capture`, { paused }),
      setCaptureThumbs: (thumbs: boolean) =>
        send<Capture>('PUT', `${base}/capture`, { thumbs }),
      /** Machines send a feed at full rate only while it may be shown, or
          always. Once the contest runs it is refused (409
          ON_DEMAND_BLINKS) unless `confirmed`: every feed blinks once. Only
          a person who accepted the dialog saying so confirms. */
      setCaptureOnDemand: ({
        on,
        confirmed,
      }: {
        on: boolean;
        confirmed: boolean;
      }) =>
        send<Capture>('PUT', `${base}/capture`, {
          on_demand: on,
          ...(confirmed ? { confirm: true } : {}),
        }),
      /** What this console hovers and picks on its feed wall, so those
          feeds warm; said again every `repeat_secs` while it holds. */
      looking: (hovered: number | null, selected: number | null) =>
        send<Looking>('POST', `${base}/feeds/looking`, { hovered, selected }),
      /** Machines count how much each screen changes, or stop. */
      setCaptureActivity: (activity: boolean) =>
        send<Capture>('PUT', `${base}/capture`, { activity }),
      /** Gives a machine a team, or none, and stops or starts it alone. */
      assignMachine: (
        machineId: number,
        assignment: { user_id: number | null; stopped: boolean },
      ) =>
        send<Capture>('PUT', `${base}/capture/agents/${machineId}`, assignment),
      /** Confirms a re-enrolled machine is the one at its seat. */
      confirmMachine: (machineId: number) =>
        send<Capture>('POST', `${base}/capture/agents/${machineId}/confirm`),
      forgetMachine: (machineId: number) =>
        send<Capture>('POST', `${base}/capture/agents/${machineId}/forget`),
      /** Assigns enrolled machines the teams the seat plan names. */
      assignFromSeatPlan: () =>
        send<{ applied: SeatsApplied; capture: Capture }>(
          'POST',
          `${base}/capture/seats`,
          {},
        ),
      /** Bilibili danmaku: on or off, the agent, what arrived. */
      danmaku: () => api.get<Danmaku>(`${base}/danmaku`),
      setDanmaku: (enabled: boolean) =>
        send<Danmaku>('PUT', `${base}/danmaku`, { enabled }),
      /** A new inbox token for the agent, shown once. */
      danmakuToken: () =>
        send<{ token: string }>('POST', `${base}/danmaku/token`),
      /** What the relay records, and the disk it records to. */
      recording: () => api.get<Recording>(`${base}/recording`),
      saveRecording: (setting: {
        mode: RecordingMode;
        retention_days: number;
      }) => send<Recording>('PUT', `${base}/recording`, setting),
      /** Opens a team's recordings: a playback token, logged with who asked. */
      playback: (userId: number) =>
        send<PlaybackGrant>('POST', `${base}/recording/playback/${userId}`),
      /** Has the relay delete every recording of the contest. */
      deleteRecordings: () =>
        send<Recording>('POST', `${base}/recording/delete`),
      /** Writes a problem's desk note; both fields empty clear it. */
      saveNote: async (
        problemId: number,
        note: { idea: string; note: string },
      ): Promise<void> => {
        const response = await api.fetch(`${base}/problems/${problemId}/note`, {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(note),
        });
        if (!response.ok) throw await toRequestError(response);
      },
    };
  }, [api, contestId]);
}

/** A lower third the desk saved: who is on camera. */
export interface LowerThirdPreset {
  name: string;
  role: string;
}

/** One change to the desk's presets, made to the list as it is. */
export type PresetsEdit = (presets: Presets) => Presets;

/** How often a change is made again to a list someone just saved. */
const PRESET_TRIES = 5;

/** The desk's presets, saved before the show and picked with a click. */
export interface Presets {
  /** Grows with every save; a save names the one it read. */
  version: number;
  lower_thirds: LowerThirdPreset[];
  notices: string[];
}

/** One move in the show's log. */
export interface LogEntry {
  id: number;
  version: number;
  action: string;
  shot?: Shot | null;
  held: boolean;
  at_ms: number;
  by: string;
  /** Auto's reason for its move, or why it stopped. */
  note?: AutoNote | null;
}

/**
 * Who a broadcast key is for: the on-air sources, the people presenting
 * the broadcast, who alone read the desk's notes, the media relay, or a
 * screen in public view (a venue screen).
 */
export type BroadcastScope =
  | 'overlay'
  | 'desk'
  | 'relay'
  | 'display'
  | 'director';

/** A broadcast key as the host lists it; the key itself is never listed. */
export interface BroadcastKey {
  id: number;
  label: string;
  hint: string;
  scope: BroadcastScope;
  created_by?: string | null;
  created_at: string;
  revoked_at?: string | null;
  last_used_at?: string | null;
}

/** The contest's broadcast sources and broadcast keys, through the host. */
export function useBroadcastApi(contestId: number) {
  const client = useApiClient();
  return useMemo(
    () => ({
      sources: async (): Promise<Source[]> => {
        const { data, error } = await client.GET(
          '/contests/{id}/broadcast/sources',
          { params: { path: { id: contestId } } },
        );
        if (error) throw error;
        return data.sources as Source[];
      },
      keys: async (): Promise<BroadcastKey[]> => {
        const { data, error } = await client.GET(
          '/contests/{id}/broadcast-keys',
          { params: { path: { id: contestId } } },
        );
        if (error) throw error;
        return data.keys;
      },
      revokeKey: async (keyId: number): Promise<void> => {
        const { error } = await client.POST(
          '/contests/{id}/broadcast-keys/{key_id}/revoke',
          { params: { path: { id: contestId, key_id: keyId } } },
        );
        if (error) throw error;
      },
      makeKey: async (
        label: string,
        scope: BroadcastScope = 'overlay',
      ): Promise<string> => {
        const { data, error } = await client.POST(
          '/contests/{id}/broadcast-keys',
          { params: { path: { id: contestId } }, body: { label, scope } },
        );
        if (error) throw error;
        return data.key;
      },
      /** A key of `scope`, with its id to revoke it by. */
      makeKeyWithId: async (
        label: string,
        scope: BroadcastScope,
      ): Promise<{ key: string; id: number }> => {
        const { data, error } = await client.POST(
          '/contests/{id}/broadcast-keys',
          { params: { path: { id: contestId } }, body: { label, scope } },
        );
        if (error) throw error;
        return { key: data.key, id: data.broadcast_key.id };
      },
      /** A display key for one venue screen: the key, and its id to
          revoke it by when the screen is forgotten. */
      makeScreenKey: async (
        label: string,
      ): Promise<{ key: string; id: number }> => {
        const { data, error } = await client.POST(
          '/contests/{id}/broadcast-keys',
          {
            params: { path: { id: contestId } },
            body: { label, scope: 'display' },
          },
        );
        if (error) throw error;
        return { key: data.key, id: data.broadcast_key.id };
      },
      /** Removes a source from the list, with the issues it reported. */
      forgetSource: async (source: string): Promise<void> => {
        const { error } = await client.DELETE(
          '/contests/{id}/broadcast/sources/{source}',
          { params: { path: { id: contestId, source } } },
        );
        if (error) throw error;
      },
    }),
    [client, contestId],
  );
}

/**
 * Runs moves one at a time, in the order asked, each on the newest show the
 * console knows: the feed's read (`latest`) or the answer to the move before
 * it, which a move queued behind it must build on before React renders it.
 * Two quick presses never race each other to the server. A move that needs
 * an earlier one to have gone through is given that one's outcome as
 * `needs`: it keeps its place in the order, and is dropped when `needs` is
 * false. `onShow` hears every show a move answers.
 */
export function useMoveQueue(
  move: (version: number, mv: Move) => Promise<Moved>,
  latest: () => Show | null,
  onShow: (show: Show) => void,
) {
  const tail = useRef<Promise<unknown>>(Promise.resolve());
  const answered = useRef<Show | null>(null);
  return useCallback(
    (
      mv: Move,
      needs?: Promise<boolean>,
    ): Promise<Moved | { dropped: true }> => {
      const run = async () => {
        if (needs && !(await needs)) return { dropped: true } as const;
        const read = latest();
        const last = answered.current;
        const show = !read
          ? last
          : last && last.version > read.version
            ? last
            : read;
        if (!show) throw new Error('no show');
        const moved = await move(show.version, mv);
        if ('show' in moved) {
          answered.current = moved.show;
          onShow(moved.show);
        }
        return moved;
      };
      const next = tail.current.then(run, run);
      tail.current = next.catch(() => undefined);
      return next;
    },
    [latest, move, onShow],
  );
}
