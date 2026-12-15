// The director console's decisions, kept apart from React so they unit-test:
// which sources need the director's eye, which teams a search finds, and
// whether two shots are the same.
import type { BoardRow, Shot, Show } from '../feed/types.ts';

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

const fold = (text: string) => text.normalize('NFKC').toLowerCase();

/**
 * The board rows a search finds, best first: by name, username, short
 * name, school or a member's name; a match at the start of a name before one inside it.
 */
export function findTeams(rows: BoardRow[], query: string, max = 8) {
  const q = fold(query.trim());
  if (!q) return [];
  const scored: { row: BoardRow; score: number }[] = [];
  for (const row of rows) {
    const names = [
      row.display_name,
      row.username,
      row.short_name ?? '',
      row.organization ?? '',
      ...(row.members ?? []),
    ].map(fold);
    let score = -1;
    for (const name of names) {
      if (name.startsWith(q)) score = Math.max(score, 2);
      else if (name.includes(q)) score = Math.max(score, 1);
    }
    if (score >= 0) scored.push({ row, score });
  }
  return scored
    .sort(
      (a, b) =>
        b.score - a.score ||
        (a.row.rank ?? Infinity) - (b.row.rank ?? Infinity),
    )
    .slice(0, max)
    .map(({ row }) => row);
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
