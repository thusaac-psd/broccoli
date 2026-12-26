import {
  errorKind,
  type IdempotentResult,
  parseApiError,
  type PluginRoutes,
  useApiClient,
  usePluginRoutes,
} from '@broccoli/web-sdk/api';
import { useCallback, useMemo, useRef } from 'react';

import type {
  Assignment,
  CaptureSwitch,
  DeskNote,
  FeedsRequest,
  LogEntry,
  Looking,
  LowerThird,
  Presets,
  RecordingSetting,
  Routes,
} from '../contract.gen.ts';
import type { Shot, Show } from '../feed/types.ts';
import type { Source } from './model.ts';

export type { LogEntry, Looking, LowerThird as LowerThirdPreset, Presets };

/** The server's refusal of a move made on an older show than the current. */
const SHOW_CHANGED = 'studio.SHOW_CHANGED';
/** The server's refusal of presets saved over a list since replaced. */
const PRESETS_CHANGED = 'studio.PRESETS_CHANGED';

const CONTEST = '/api/plugins/studio/contests/{contest_id}';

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

/** Posts `mv`, made on the show at `version`, to its route. */
function postMove(
  routes: PluginRoutes<Routes>,
  path: { contest_id: number },
  version: number,
  mv: Move,
): Promise<IdempotentResult<Show>> {
  switch (mv.kind) {
    case 'preview':
      return routes.post(`${CONTEST}/preview`, {
        path,
        body: { version, shot: mv.shot },
      });
    case 'hold':
      return routes.post(`${CONTEST}/hold`, {
        path,
        body: { version, held: mv.held },
      });
    case 'pin':
      return routes.post(`${CONTEST}/pin`, {
        path,
        body: { version, run: mv.run },
      });
    case 'update-slate':
      return routes.post(`${CONTEST}/slates/{slate_id}/update-on-air`, {
        path: { ...path, slate_id: mv.slate },
        body: { version },
      });
    case 'take':
      return routes.post(`${CONTEST}/take`, { path, body: { version } });
    case 'undo':
      return routes.post(`${CONTEST}/undo`, { path, body: { version } });
    case 'auto-on':
      return routes.post(`${CONTEST}/auto/on`, { path, body: { version } });
    case 'auto-off':
      return routes.post(`${CONTEST}/auto/off`, { path, body: { version } });
    case 'auto-pause':
      return routes.post(`${CONTEST}/auto/pause`, {
        path,
        body: { version, paused: mv.paused },
      });
    case 'chat-preview':
      return routes.post(`${CONTEST}/danmaku/preview`, {
        path,
        body: { version, msg_id: mv.msgId },
      });
    case 'chat-off':
      return routes.post(`${CONTEST}/danmaku/off`, { path, body: { version } });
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

/**
 * The studio's routes for one contest, as the signed-in director: the
 * moves, the show as staff read it, and its log.
 */
export function useStudioApi(contestId: number) {
  const routes = usePluginRoutes<Routes>('studio');
  return useMemo(() => {
    const path = { contest_id: contestId };
    const switchCapture = (change: CaptureSwitch) =>
      routes.send('PUT', `${CONTEST}/capture`, { path, body: change });
    return {
      move: async (version: number, mv: Move): Promise<Moved> => {
        const result = await postMove(routes, path, version, mv);
        if (result.settled && result.data) return { show: result.data };
        return { unknown: true };
      },
      show: () => routes.get(`${CONTEST}/show`, { path }),
      log: (limit = 50) =>
        routes.get(`${CONTEST}/log`, { path, query: { limit } }),
      /** The whole log, oldest first, for its CSV file. */
      logExport: () => routes.get(`${CONTEST}/log/export`, { path }),
      crib: () => routes.get(`${CONTEST}/crib`, { path }),
      /** The director's suggestions, as studio serves them to staff. */
      suggestions: () => routes.get(`${CONTEST}/suggestions`, { path }),
      presets: () => routes.get(`${CONTEST}/presets`, { path }),
      /** The contest's slates, as the console lists them. */
      slates: () => routes.get(`${CONTEST}/slates`, { path }),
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
          try {
            return await routes.send('PUT', `${CONTEST}/presets`, {
              path,
              body: edit(presets),
            });
          } catch (error) {
            const changed = parseApiError(error)?.code === PRESETS_CHANGED;
            if (!changed || tries === PRESET_TRIES) throw error;
          }
          presets = await routes.get(`${CONTEST}/presets`, { path });
        }
      },
      feeds: () => routes.get(`${CONTEST}/feeds`, { path }),
      /** The relay and every team's feeds. */
      relayFeeds: () => routes.get(`${CONTEST}/relay/feeds`, { path }),
      /** Sets the relay team feeds play from; null takes them off. */
      saveFeeds: (feeds: FeedsRequest) =>
        routes.send('PUT', `${CONTEST}/feeds`, { path, body: feeds }),
      /** Lets team screens on air while results are hidden, or stops it. */
      setScreensWhileHeld: (on: boolean) =>
        routes.send('PUT', `${CONTEST}/feeds/screens-while-held`, {
          path,
          body: { on },
        }),
      /** The contest's capture machines, its code and its teams. */
      capture: () => routes.get(`${CONTEST}/capture`, { path }),
      makeCaptureCode: () =>
        routes.send('POST', `${CONTEST}/capture/code`, { path }),
      revokeCaptureCode: () =>
        routes.send('POST', `${CONTEST}/capture/code/revoke`, { path }),
      /** Stops or resumes capture on every machine. */
      setCapturePaused: (paused: boolean) => switchCapture({ paused }),
      /** Keeps machines capturing after the contest is over, or lets them
          stop. */
      setCaptureAfterEnd: (on: boolean) => switchCapture({ after_end: on }),
      setCaptureThumbs: (thumbs: boolean) => switchCapture({ thumbs }),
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
        switchCapture({
          on_demand: on,
          ...(confirmed ? { confirm: true } : {}),
        }),
      /** What this console hovers and picks on its feed wall, so those
          feeds warm; said again every `repeat_secs` while it holds. */
      looking: (hovered: number | null, selected: number | null) =>
        routes.send('POST', `${CONTEST}/feeds/looking`, {
          path,
          body: { hovered, selected },
        }),
      /** Machines count how much each screen changes, or stop. */
      setCaptureActivity: (activity: boolean) => switchCapture({ activity }),
      /** Gives a machine a team, or none, and stops or starts it alone. */
      assignMachine: (machineId: number, assignment: Assignment) =>
        routes.send('PUT', `${CONTEST}/capture/agents/{agent_id}`, {
          path: { ...path, agent_id: machineId },
          body: assignment,
        }),
      /** Confirms a re-enrolled machine is the one at its seat. */
      confirmMachine: (machineId: number) =>
        routes.send('POST', `${CONTEST}/capture/agents/{agent_id}/confirm`, {
          path: { ...path, agent_id: machineId },
        }),
      /** Confirms several re-enrolled machines at once. */
      confirmMachines: (agents: number[]) =>
        routes.send('POST', `${CONTEST}/capture/confirm`, {
          path,
          body: { agents },
        }),
      forgetMachine: (machineId: number) =>
        routes.send('POST', `${CONTEST}/capture/agents/{agent_id}/forget`, {
          path: { ...path, agent_id: machineId },
        }),
      /** Assigns enrolled machines the teams the seat plan names. */
      assignFromSeatPlan: () =>
        routes.send('POST', `${CONTEST}/capture/seats`, { path }),
      /** Bilibili danmaku: on or off, the agent, what arrived. */
      danmaku: () => routes.get(`${CONTEST}/danmaku`, { path }),
      setDanmaku: (enabled: boolean) =>
        routes.send('PUT', `${CONTEST}/danmaku`, { path, body: { enabled } }),
      /** A new inbox token for the agent, shown once. */
      danmakuToken: () =>
        routes.send('POST', `${CONTEST}/danmaku/token`, { path }),
      /** What the relay records, and the disk it records to. */
      recording: () => routes.get(`${CONTEST}/recording`, { path }),
      saveRecording: (setting: RecordingSetting) =>
        routes.send('PUT', `${CONTEST}/recording`, { path, body: setting }),
      /** Opens a team's recordings: a playback token, logged with who asked. */
      playback: (userId: number) =>
        routes.send('POST', `${CONTEST}/recording/playback/{user_id}`, {
          path: { ...path, user_id: userId },
        }),
      /** Has the relay delete every recording of the contest. */
      deleteRecordings: () =>
        routes.send('POST', `${CONTEST}/recording/delete`, { path }),
      /** Takes a relay no longer in use off the list of those holding
          recordings, once they are deleted there by hand. */
      forgetRecordingRelay: (instance: string) =>
        routes.send('POST', `${CONTEST}/recording/relays/{instance}/forget`, {
          path: { ...path, instance },
        }),
      /** Writes a problem's desk note; both fields empty clear it. */
      saveNote: (problemId: number, note: DeskNote) =>
        routes.send('PUT', `${CONTEST}/problems/{problem_id}/note`, {
          path: { ...path, problem_id: problemId },
          body: note,
        }),
    };
  }, [routes, contestId]);
}

/** One change to the desk's presets, made to the list as it is. */
export type PresetsEdit = (presets: Presets) => Presets;

/** How often a change is made again to a list someone just saved. */
const PRESET_TRIES = 5;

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
