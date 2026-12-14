import { serverNow, useApiBasePath, useApiFetch } from '@broccoli/web-sdk/api';
import { sleep } from '@broccoli/web-sdk/utils';
import { useEffect, useState } from 'react';

import { RELEASE } from '../heartbeat.ts';
import type { ObsSocket } from './obs-socket.ts';
import {
  type BrowserInput,
  type Reload,
  Reloader,
  type SourceHealth,
  sourcesInObs,
} from './refresh.ts';

/** How often the sources' health is read. */
const EVERY_MS = 5_000;
/** Reloads the dock lists, latest first. */
const SHOWN = 5;

export interface Reloaded extends Reload {
  /** Epoch milliseconds, by the server's clock. */
  at: number;
}

/**
 * Reloads, through `socket`, each browser source of this contest in OBS
 * that the server reads as silent (`Reloader`), and tells Operations under
 * that source's name. `source` is the name this dock reports as. Returns
 * the latest reloads.
 */
export function useReloads(
  contestId: number,
  key: string | null,
  socket: ObsSocket | null,
  source: string,
): Reloaded[] {
  const base = useApiBasePath();
  const apiFetch = useApiFetch();
  const [reloaded, setReloaded] = useState<Reloaded[]>([]);

  useEffect(() => {
    if (!key || !socket) return;
    const controller = new AbortController();
    const reloader = new Reloader(source);
    const keyed = (path: string, init: RequestInit = {}) =>
      apiFetch(`${base}/contests/${contestId}/broadcast/${path}`, {
        ...init,
        headers: {
          ...init.headers,
          'X-Broadcast-Key': key,
        },
        signal: controller.signal,
      });

    const inputs = async (): Promise<BrowserInput[]> => {
      const { inputs } = await socket.request<{
        inputs: { inputName: string }[];
      }>('GetInputList', { inputKind: 'browser_source' });
      return Promise.all(
        inputs.map(async ({ inputName }) => {
          const { inputSettings } = await socket.request<{
            inputSettings: { url?: unknown };
          }>('GetInputSettings', { inputName });
          return {
            inputName,
            url: typeof inputSettings.url === 'string' ? inputSettings.url : '',
          };
        }),
      );
    };

    const round = async () => {
      let health: SourceHealth[];
      try {
        const response = await keyed('health');
        if (!response.ok) throw new Error(`health ${response.status}`);
        const { sources } = (await response.json()) as {
          sources: { source: string; health: SourceHealth['health'] }[];
        };
        health = sources.map((s) => ({ source: s.source, health: s.health }));
      } catch (error) {
        if (!controller.signal.aborted) reloader.failed(performance.now());
        throw error;
      }
      const inObs = health.some((s) => s.health === 'silent')
        ? sourcesInObs(await inputs(), contestId)
        : new Map<string, string>();
      // Spans between this dock's own reads, on a clock that only moves
      // forward: the server clock estimate may step as it settles.
      const due = reloader.due(health, inObs, performance.now());
      for (const reload of due) {
        await socket.request('PressInputPropertiesButton', {
          inputName: reload.inputName,
          propertyName: 'refreshnocache',
        });
        setReloaded((list) =>
          [{ ...reload, at: serverNow() }, ...list].slice(0, SHOWN),
        );
        // Operations sees it under the source that was reloaded.
        void keyed('issues', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            source: reload.source,
            condition: 'reloaded',
            summary: `Reloaded by the OBS dock after ${reload.silentSecs} s silent`,
            release: RELEASE,
          }),
        }).catch(() => {});
      }
    };

    void (async () => {
      while (!controller.signal.aborted) {
        try {
          await round();
        } catch {
          // OBS or the server did not answer: the next round asks again.
        }
        await sleep(EVERY_MS, controller.signal);
      }
    })();
    return () => controller.abort();
  }, [apiFetch, base, contestId, key, socket, source]);

  return reloaded;
}
