import { formatTime } from '@broccoli/web-sdk/i18n';

import type { MatchView } from '../types.ts';
import { problemPath } from './links.ts';
import { playerLabel } from './player.ts';
import { gameLabel, playerStage, sideOf } from './stage.ts';

interface Notice {
  /** What is told once: the same game or ranking has the same key. */
  key: string;
  matchId: number;
}

/** A 小局 of the viewer's was settled. */
export interface GameEnded extends Notice {
  kind: 'ended';
  label: ReturnType<typeof gameLabel>;
  result: 'won' | 'lost' | 'timeout';
  score: [number, number];
}

/** The viewer may rank the opponent's problems, until `deadlineMs` if set. */
export interface RankingOpen extends Notice {
  kind: 'ranking';
  opponent: string;
  deadlineMs: number | null;
}

/** A 小局 of the viewer's opened on `problemId`. */
export interface GameStarted extends Notice {
  kind: 'started';
  label: ReturnType<typeof gameLabel>;
  problemId: number | null;
}

export type GameNotification = GameEnded | RankingOpen | GameStarted;

/** What the viewer has to do in `match` now, if it is something new to act on. */
function openTask(
  match: MatchView,
  viewerId: number,
): RankingOpen | GameStarted | null {
  const side = sideOf(match, viewerId);
  if (side === null) return null;
  if (match.state === 'ordering') {
    // Already ranked: the player has nothing to be called back for.
    if ((side === 'a' ? match.order_b : match.order_a) !== null) return null;
    return {
      kind: 'ranking',
      // The deadline tells a stage opened again after a new setup apart.
      key: `ranking:${match.id}:${match.ordering_deadline_ms ?? ''}`,
      matchId: match.id,
      opponent:
        side === 'a'
          ? playerLabel(match.player_b_name, match.player_b)
          : playerLabel(match.player_a_name, match.player_a),
      deadlineMs: match.ordering_deadline_ms,
    };
  }
  const stage = playerStage(match, side);
  if (stage.kind !== 'play') return null;
  const game = match.games.find((g) => g.index === stage.game && !g.decided);
  return game
    ? {
        kind: 'started',
        key: `started:${match.id}:${game.index}:${game.opened_at_ms}`,
        matchId: match.id,
        label: gameLabel(match, game.index),
        problemId: stage.problemId,
      }
    : null;
}

/**
 * What happened in the viewer's matches since `seen`: settled games, earlier
 * rounds included, then the ranking or game open now. One that opened and
 * closed in between is not told: there is nothing left to do about it.
 */
export function gameUpdates(
  matches: MatchView[],
  viewerId: number,
  seen: string[] | null,
): { notifications: GameNotification[]; seen: string[] } {
  const known = new Set(seen ?? []);
  const notifications: GameNotification[] = [];
  const tell = (notification: GameNotification) => {
    // The first snapshot establishes a baseline, not a batch of old alerts.
    if (seen !== null && !known.has(notification.key))
      notifications.push(notification);
    known.add(notification.key);
  };
  for (const match of matches
    .filter((m) => m.player_a === viewerId || m.player_b === viewerId)
    .sort((a, b) => a.round - b.round)) {
    let scoreA = 0;
    let scoreB = 0;
    for (const game of match.games) {
      if (!game.decided) continue;
      scoreA += Number(game.winner === match.player_a);
      scoreB += Number(game.winner === match.player_b);
      tell({
        kind: 'ended',
        key: `game:${match.id}:${game.index}:${game.opened_at_ms}`,
        matchId: match.id,
        label: gameLabel(match, game.index),
        result:
          game.winner === null
            ? 'timeout'
            : game.winner === viewerId
              ? 'won'
              : 'lost',
        score:
          viewerId === match.player_a ? [scoreA, scoreB] : [scoreB, scoreA],
      });
    }
    const task = openTask(match, viewerId);
    if (task) tell(task);
  }
  return { notifications, seen: [...known] };
}

/** Where a notification leads: the game's problem, else the viewer's match. */
export function notificationPath(
  contestId: number,
  notification: GameNotification,
): string {
  return notification.kind === 'started' && notification.problemId !== null
    ? problemPath(contestId, notification.problemId)
    : `/contests/${contestId}`;
}

export function gameNotificationText(
  notification: GameNotification,
  t: (key: string, params?: Record<string, string | number>) => string,
  locale: string,
): { title: string; body: string; action: string } {
  switch (notification.kind) {
    case 'ranking':
      return {
        title: t('codelink-bracket.notifications.rankingTitle'),
        body:
          notification.deadlineMs === null
            ? t('codelink-bracket.notifications.ranking', {
                name: notification.opponent,
              })
            : t('codelink-bracket.notifications.rankingUntil', {
                name: notification.opponent,
                time: formatTime(notification.deadlineMs, locale),
              }),
        action: t('codelink-bracket.notifications.rank'),
      };
    case 'started':
      return {
        title: t('codelink-bracket.notifications.startedTitle', {
          game: t(...notification.label),
        }),
        body: t('codelink-bracket.notifications.started'),
        action: t(
          notification.problemId === null
            ? 'codelink-bracket.notifications.view'
            : 'codelink-bracket.my.solve',
        ),
      };
    case 'ended':
      return {
        title: t('codelink-bracket.notifications.title', {
          game: t(...notification.label),
        }),
        body: t(`codelink-bracket.notifications.${notification.result}`, {
          own: notification.score[0],
          opponent: notification.score[1],
        }),
        action: t('codelink-bracket.notifications.view'),
      };
  }
}

/** Atomic IndexedDB add arbitrates simultaneous deliveries in different tabs. */
export function claimDesktopNotification(key: string): Promise<boolean> {
  return new Promise((resolve, reject) => {
    let settled = false;
    const request = indexedDB.open('broccoli-codelink-notifications', 1);
    request.onupgradeneeded = () => {
      request.result.createObjectStore('delivered');
    };
    const fail = (error: unknown) => {
      settled = true;
      reject(error);
    };
    request.onerror = () => fail(request.error);
    request.onblocked = () => fail(new Error('Notification storage blocked'));
    request.onsuccess = () => {
      const db = request.result;
      if (settled) {
        db.close();
        return;
      }
      db.onversionchange = () => db.close();
      try {
        const tx = db.transaction('delivered', 'readwrite');
        // When it was delivered, by this machine's clock; never compared.
        // eslint-disable-next-line no-restricted-properties
        const add = tx.objectStore('delivered').add(Date.now(), key);
        let duplicate = false;
        add.onerror = () => {
          duplicate = add.error?.name === 'ConstraintError';
        };
        tx.oncomplete = () => {
          db.close();
          settled = true;
          resolve(true);
        };
        tx.onabort = () => {
          db.close();
          settled = true;
          if (duplicate) resolve(false);
          else reject(tx.error);
        };
      } catch (error) {
        db.close();
        fail(error);
      }
    };
  });
}

/** Storage may be disabled by the browser; page notifications still work. */
export function readStorage(
  storage: 'localStorage' | 'sessionStorage',
  key: string,
): string | null {
  try {
    return window[storage].getItem(key);
  } catch {
    return null;
  }
}

export function writeStorage(
  storage: 'localStorage' | 'sessionStorage',
  key: string,
  value: string,
): void {
  try {
    window[storage].setItem(key, value);
  } catch {
    // In-memory state remains usable when persistence is unavailable.
  }
}
