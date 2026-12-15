import { useApiBasePath, useApiFetch } from '@broccoli/web-sdk/api';
import { sleep } from '@broccoli/web-sdk/utils';
import { useEffect, useRef } from 'react';

import pkg from '../package.json' with { type: 'json' };

/** The release a screen reports: what the studio's list compares. */
export const RELEASE = `studio@${pkg.version}`;

/** How often a screen tells the studio how it stands. The studio calls a
    screen silent after 10 s, so three beats can be lost first. */
const BEAT_MS = 3_000;

interface Beat {
  contestId: number;
  key: string | null;
  /** The screen's name in the studio's list of sources. */
  source: string;
  /**
   * What sort of screen it is: `overlay` for one that draws the show, which
   * the studio holds to Program; `check` for a check card, which never
   * draws it and so is never counted as an overlay; `mc` for the MC's
   * page; `dock` for the dock in OBS, which says how the stream stands;
   * `venue` for a screen in the hall or on a team's machine.
   */
  kind: 'overlay' | 'check' | 'mc' | 'dock' | 'venue';
  /** What it draws now. */
  showing: string;
  showVersion: number | null;
  /** How old its contest data is, or null before the first read. */
  dataAgeMs: () => number | null;
  /** For the dock: whether OBS is sending the stream, or null when it
      cannot tell. Operations is alerted when it stays off in a contest. */
  streaming?: boolean | null;
  /** Whether Operations watches it as it watches an overlay: alerted
      once it goes silent in a contest. */
  watched?: boolean;
  /** Whether it does part of its work only: for an overlay, that it
      cannot reach the team feeds. Operations is alerted once it lasts. */
  degraded?: boolean;
}

/**
 * Reports what the screen shows, every `BEAT_MS`, so the studio sees a
 * screen that went silent, fell behind or missed a take. Without a key it
 * reports nothing: the studio would refuse it. A failed report is dropped;
 * the next one says the same.
 */
export function useHeartbeat(beat: Beat) {
  const base = useApiBasePath();
  const apiFetch = useApiFetch();
  const latest = useRef(beat);
  latest.current = beat;
  const { contestId, key } = beat;
  useEffect(() => {
    if (!key) return;
    const controller = new AbortController();
    void (async () => {
      while (!controller.signal.aborted) {
        const now = latest.current;
        const body = {
          source: now.source.slice(0, 64),
          kind: now.kind,
          showing: now.showing,
          show_version: now.showVersion ?? undefined,
          data_age_ms: now.dataAgeMs() ?? undefined,
          release: RELEASE,
          streaming: now.streaming ?? undefined,
          degraded: now.degraded ?? false,
          watched: now.watched ?? false,
        };
        try {
          await apiFetch(`${base}/contests/${contestId}/broadcast/heartbeat`, {
            method: 'POST',
            headers: {
              'Content-Type': 'application/json',
              'X-Broadcast-Key': key,
            },
            body: JSON.stringify(body),
            signal: controller.signal,
          });
        } catch {
          // Unreached: the next beat reports the same state.
        }
        await sleep(BEAT_MS, controller.signal);
      }
    })();
    return () => controller.abort();
  }, [apiFetch, base, contestId, key]);
}
