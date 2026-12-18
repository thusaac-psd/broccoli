import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import { useCallback, useEffect, useRef, useState } from 'react';

import type { Capture, RelayStatus, Show } from '../feed/types.ts';
import type { Suggestion } from '../suggestions/suggestions.ts';
import { type Move, type Moved, useStudioApi } from './api.ts';
import { autoStep, BEAT_MS, teamShowable } from './auto.ts';

/** This console's own id for auto-cut: random, made when it opens. Read
    from `getRandomValues`, which a page served over plain http has too. */
function newConsoleId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(12));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

/**
 * Auto on this console: its id, whether it drives Auto, and, while it
 * does, the beat that keeps it driving and a step each second (a cut to
 * the best fresh suggestion, or the way back). A driver that went away is
 * stopped by the server at the next read of the show, which every page then
 * hears.
 */
export function useAutoCut({
  show,
  suggestions,
  nowMs,
  screens,
  showable,
  queue,
  beat,
  reread,
}: {
  show: Show | null;
  suggestions: readonly Suggestion[];
  /** The server's clock. */
  nowMs: number;
  /** A team's screen may go on air now. */
  screens: boolean;
  showable: (team: number) => boolean;
  /** Sends a move without telling the director it was refused: a refused
      auto move only waits for the next step. */
  queue: (mv: Move) => Promise<Moved>;
  beat: (console: string) => Promise<{ driving: boolean }>;
  reread: () => void;
}) {
  const [consoleId] = useState(newConsoleId);
  const driving = show?.auto?.driver?.console === consoleId;
  const on = Boolean(show?.auto?.driver);

  // When this console first saw each suggestion, so only news is cut to.
  const firstSeen = useRef(new Map<string, number>());
  const nowRef = useRef(nowMs);
  nowRef.current = nowMs;
  useEffect(() => {
    const seen = firstSeen.current;
    const ids = new Set(suggestions.map((suggestion) => suggestion.id));
    for (const id of seen.keys()) if (!ids.has(id)) seen.delete(id);
    for (const id of ids) if (!seen.has(id)) seen.set(id, nowRef.current);
  }, [suggestions]);

  useEffect(() => {
    if (!driving) return;
    const id = window.setInterval(() => {
      beat(consoleId).then(
        (answer) => {
          if (!answer.driving) reread();
        },
        () => undefined,
      );
    }, BEAT_MS);
    return () => window.clearInterval(id);
  }, [beat, consoleId, driving, reread]);

  const busy = useRef(false);
  // The show the last auto move answered: a step decided on an older show,
  // an effect of a render the answer had not reached yet, would make the
  // same move again.
  const answered = useRef(0);
  const second = Math.floor(nowMs / 1000);
  useEffect(() => {
    if (!driving || busy.current) return;
    const next = autoStep({
      show,
      console: consoleId,
      nowMs: second * 1000,
      suggestions,
      firstSeen: firstSeen.current,
      showable,
      answered: answered.current,
    });
    if (!next) return;
    busy.current = true;
    const mv: Move =
      next.kind === 'cut'
        ? {
            kind: 'auto-cut',
            console: consoleId,
            shot: next.suggestion.shot,
            why: next.why,
            screens,
          }
        : { kind: 'auto-return', console: consoleId };
    queue(mv)
      .then(
        (moved) => {
          if ('show' in moved) answered.current = moved.show.version;
        },
        () => reread(),
      )
      .finally(() => {
        busy.current = false;
      });
  }, [
    consoleId,
    driving,
    queue,
    reread,
    screens,
    second,
    show,
    showable,
    suggestions,
  ]);

  return { consoleId, driving, on };
}

/** How often auto-cut reads the relay and the capture machines. */
const FEEDS_POLL_MS = 5_000;

/**
 * Whether a team's feed may go on air now (`teamShowable`), from the relay
 * and the capture machines, read only while a relay is set: the same reads
 * the feed wall makes, so the two share them.
 */
export function useShowable(
  contestId: number,
  relayUrl: string | null,
  screens: boolean,
): (team: number) => boolean {
  const studio = useStudioApi(contestId);
  const relayState = useQueryState(
    useLiveQuery<RelayStatus>({
      queryKey: ['studio', String(contestId), 'relay'],
      queryFn: studio.relayFeeds,
      pace: FEEDS_POLL_MS,
      live: { pollOnly: 'the relay reports its feeds with no event' },
      enabled: relayUrl !== null,
    }),
  );
  const captureState = useQueryState(
    useLiveQuery<Capture>({
      queryKey: ['studio', String(contestId), 'capture'],
      queryFn: studio.capture,
      pace: FEEDS_POLL_MS,
      live: {
        pollOnly:
          'machines report by beating, with no event: their state moves with time',
      },
      enabled: relayUrl !== null,
    }),
  );
  const relay = relayState.status === 'data' ? relayState.data : null;
  const capture = captureState.status === 'data' ? captureState.data : null;
  return useCallback(
    (team: number) => teamShowable({ relayUrl, relay, capture, team, screens }),
    [capture, relay, relayUrl, screens],
  );
}
