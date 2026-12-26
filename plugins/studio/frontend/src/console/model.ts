// The director console's decisions, kept apart from React so they unit-test:
// which sources need the director's eye, which teams a search finds, and
// whether two shots are the same.
import { type Seats, teamMatch } from '../feed/team-search.ts';
import type { BoardRow, FeedRun, RunFeed, Shot, Show } from '../feed/types.ts';

/** One source as `listBroadcastSources` answers it. */
export interface Source {
  source: string;
  kind: string;
  health: 'live' | 'behind' | 'degraded' | 'silent';
  key_label: string;
  showing: string;
  show_version: number | null;
  data_age_ms: number | null;
  release: string;
  address: string | null;
  last_seen_at: string;
}

/**
 * How a source stands for the director: the host's own health (an overlay
 * reports itself `degraded` while it cannot reach the team feeds), and
 * `lagging` for a live overlay that still shows something other than what
 * is on air once a take has had `GRACE_MS` to reach it.
 */
export type Standing = 'live' | 'lagging' | 'behind' | 'degraded' | 'silent';

/** How long a take may take to reach an overlay before it counts. */
export const GRACE_MS = 5_000;

/** What is on air, as the overlays name it, and since when. */
export interface OnAir {
  showing: string;
  sinceMs: number | null;
}

export function standing(
  source: Source,
  onAir: OnAir | null,
  nowMs: number,
): Standing {
  if (source.health !== 'live') return source.health;
  if (
    onAir &&
    source.kind === 'overlay' &&
    source.showing !== 'loading' &&
    source.showing !== onAir.showing &&
    (onAir.sinceMs === null || nowMs - onAir.sinceMs > GRACE_MS)
  ) {
    return 'lagging';
  }
  return 'live';
}

/** The worse first, so the list opens on what needs the director. */
const ORDER: Record<Standing, number> = {
  silent: 0,
  degraded: 1,
  behind: 2,
  lagging: 3,
  live: 4,
};

export function bySeverity(
  sources: Source[],
  onAir: OnAir | null,
  nowMs: number,
): { source: Source; standing: Standing }[] {
  return sources
    .map((source) => ({ source, standing: standing(source, onAir, nowMs) }))
    .sort(
      (a, b) =>
        ORDER[a.standing] - ORDER[b.standing] ||
        a.source.source.localeCompare(b.source.source),
    );
}

/** How many sources stand each way. */
export function tally(
  sources: { standing: Standing }[],
): Record<Standing, number> {
  const counts: Record<Standing, number> = {
    live: 0,
    lagging: 0,
    behind: 0,
    degraded: 0,
    silent: 0,
  };
  for (const { standing } of sources) counts[standing] += 1;
  return counts;
}

/**
 * The board rows a search finds (`teamMatch`), best first: a match at the
 * start of a name before one inside it, then by rank. `seats` lets a seat
 * find its team.
 */
export function findTeams(
  rows: BoardRow[],
  query: string,
  max = 8,
  seats?: Seats,
) {
  if (!query.trim()) return [];
  return rows
    .map((row) => ({
      row,
      score: teamMatch(row, query, seats?.get(row.user_id)),
    }))
    .filter(({ score }) => score > 0)
    .sort(
      (a, b) =>
        b.score - a.score ||
        (a.row.rank ?? Infinity) - (b.row.rank ?? Infinity),
    )
    .slice(0, max)
    .map(({ row }) => row);
}

/** `team`'s runs in `feed`, latest first. */
export function runsOf(feed: RunFeed | null, team: number): FeedRun[] {
  return (feed?.runs ?? [])
    .filter((run) => run.user_id === team)
    .sort((a, b) => b.contest_seconds - a.contest_seconds || b.id - a.id);
}

/** Whether two shots draw the same: params compared by value. */
export function sameShot(
  a: Shot | null | undefined,
  b: Shot | null | undefined,
) {
  if (!a || !b) return a === b;
  return a.scene === b.scene && stable(a.params) === stable(b.params);
}

function stable(params: Record<string, unknown> | undefined): string {
  const entries = Object.entries(params ?? {})
    .filter(([, value]) => value !== undefined && value !== '')
    .sort(([a], [b]) => a.localeCompare(b));
  return JSON.stringify(entries);
}

/** A shot's params with empty fields left out, as the server stores them. */
export function cleanParams(
  params: Record<string, unknown>,
): Record<string, unknown> {
  return Object.fromEntries(
    Object.entries(params).filter(
      ([, value]) =>
        value !== undefined &&
        value !== null &&
        !(typeof value === 'string' && value.trim() === ''),
    ),
  );
}

/** The newer of two reads of the show. */
export function newer(a: Show | null, b: Show | null): Show | null {
  if (!a) return b;
  if (!b) return a;
  return b.version > a.version ? b : a;
}
