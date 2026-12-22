// The console's feed wall: every team as a tile playing the small copies
// of its screen and webcam, so the director sees who to cut to before
// cutting. Kept apart from React so it unit-tests: which teams a filter
// shows, which tiles play, and what a tile that does not play says.
import { BOARD_ROWS } from '../cells.ts';
import type { BoardRow, RelayFeed, RelayTeam } from './types.ts';

/** Which teams the wall shows. */
export type WallFilter = 'all' | 'top' | 'around' | 'pending' | 'suggested';

export const WALL_FILTERS: readonly WallFilter[] = [
  'all',
  'top',
  'around',
  'pending',
  'suggested',
];

/** What each tile plays. */
export type WallView = 'both' | 'screen' | 'cam';

export const WALL_VIEWS: readonly WallView[] = ['both', 'screen', 'cam'];

/** The teams the `top` filter shows: the board's first page. */
export const WALL_TOP = BOARD_ROWS;
/** The teams on each side of the chosen one that `around` shows. */
export const WALL_AROUND = 6;
/**
 * The most tiles that play at once, each up to two streams of about
 * 60 kbps: 96 streams measured at a third of a core and under 6 Mbps in
 * Chromium. Tiles past it show their last frame.
 */
export const WALL_LIVE_MAX = 48;
/** The fewest tiles a struggling console still plays. */
export const WALL_LIVE_MIN = 8;

export interface WallOptions {
  filter: WallFilter;
  /** The team `around` centres on: the one in preview, else on air. */
  around: number | null;
  /** The teams suggested now, most worth a cut first. */
  suggested: readonly number[];
  /** Only this school, where one is picked. */
  school: string | null;
  /** What the director typed: part of a name, a school or a seat. */
  query: string;
  /** Each team's room and seat, from the relay's table. */
  seats: ReadonlyMap<number, { room: string | null; seat: string | null }>;
}

/** The school a row belongs to, as the wall groups it. */
export function schoolOf(row: BoardRow): string | null {
  return row.organization?.trim() || row.short_name?.trim() || null;
}

/** Every school on the board, each once, in alphabetical order. */
export function schools(rows: readonly BoardRow[]): string[] {
  const names = new Set<string>();
  for (const row of rows) {
    const school = schoolOf(row);
    if (school) names.add(school);
  }
  return [...names].sort((a, b) => a.localeCompare(b));
}

/** A team has a run waiting for its verdict. */
export function hasPending(row: BoardRow): boolean {
  return row.cells.some(
    (cell) => cell.status !== 'solved' && (cell.pending ?? 0) > 0,
  );
}

/** Where a team sits, as the director reads it off a desk: "A-12". */
export function seatLabel(
  where: { room: string | null; seat: string | null } | undefined,
): string | null {
  if (!where?.seat) return null;
  return where.room ? `${where.room} ${where.seat}` : where.seat;
}

/** The teams the wall shows, in the order it shows them. */
export function wallTeams(
  rows: readonly BoardRow[],
  options: WallOptions,
): BoardRow[] {
  let shown: BoardRow[];
  switch (options.filter) {
    case 'top':
      shown = rows.slice(0, WALL_TOP);
      break;
    case 'around': {
      const at = rows.findIndex((row) => row.user_id === options.around);
      shown =
        at < 0
          ? []
          : rows.slice(Math.max(0, at - WALL_AROUND), at + WALL_AROUND + 1);
      break;
    }
    case 'pending':
      shown = rows.filter(hasPending);
      break;
    case 'suggested': {
      const byId = new Map(rows.map((row) => [row.user_id, row]));
      shown = [...new Set(options.suggested)]
        .map((id) => byId.get(id))
        .filter((row): row is BoardRow => row !== undefined);
      break;
    }
    case 'all':
      shown = [...rows];
      break;
    default:
      shown = options.filter satisfies never;
  }
  if (options.school) {
    shown = shown.filter((row) => schoolOf(row) === options.school);
  }
  const query = options.query.trim().toLocaleLowerCase();
  if (query) {
    shown = shown.filter((row) =>
      [
        row.display_name,
        row.username,
        row.organization,
        row.short_name,
        seatLabel(options.seats.get(row.user_id)),
        options.seats.get(row.user_id)?.seat,
      ].some((text) => text?.toLocaleLowerCase().includes(query)),
    );
  }
  return shown;
}

/**
 * The teams of `rows`, in wall order, whose tiles can play: a tile whose
 * team sends nothing would only hold a play slot it cannot use.
 */
export function playOrder(
  rows: readonly BoardRow[],
  {
    thumbs,
    teams,
    view,
  }: {
    thumbs: boolean;
    teams: ReadonlyMap<number, RelayTeam>;
    view: WallView;
  },
): number[] {
  return rows
    .filter(
      (row) =>
        tileWhy({
          relay: true,
          thumbs,
          team: teams.get(row.user_id),
          view,
          live: true,
        }) === null,
    )
    .map((row) => row.user_id);
}

/**
 * The tiles that play: of the tiles that can, in wall order (`order`),
 * those on screen, up to `cap`. A hidden page plays none.
 */
export function liveTiles(
  order: readonly number[],
  visible: ReadonlySet<number>,
  cap: number,
  hidden: boolean,
): Set<number> {
  const live = new Set<number>();
  if (hidden) return live;
  for (const id of order) {
    if (live.size >= cap) break;
    if (visible.has(id)) live.add(id);
  }
  return live;
}

/**
 * The next cap after a window in which the page's longest frame took
 * `longestFrameMs`: halved while the console stutters, grown back one
 * step at a time once it is smooth.
 */
export function nextCap(cap: number, longestFrameMs: number): number {
  if (longestFrameMs > 250) return Math.max(WALL_LIVE_MIN, Math.floor(cap / 2));
  if (longestFrameMs < 100) return Math.min(WALL_LIVE_MAX, cap + 4);
  return cap;
}

/** Why a tile shows no picture, or null when it may play. */
export type TileWhy =
  | 'noRelay'
  | 'copiesOff'
  | 'never'
  | 'down'
  | 'copyLost'
  | 'resting'
  | null;

/**
 * What a tile says instead of a picture: no relay set, the small copies
 * turned off, the team's machine never sending or stopped, its small copy
 * lost while the full feed runs (the server restarts it off air), or the tile is
 * past the cap or off screen and rests on its last frame.
 */
export function tileWhy({
  relay,
  thumbs,
  team,
  view,
  live,
}: {
  relay: boolean;
  thumbs: boolean;
  team: RelayTeam | undefined;
  view: WallView;
  live: boolean;
}): TileWhy {
  if (!relay) return 'noRelay';
  if (!thumbs) return 'copiesOff';
  if (team) {
    const feeds: RelayFeed[] =
      view === 'cam'
        ? [team.cam]
        : view === 'screen'
          ? [team.screen]
          : [team.screen, team.cam];
    if (feeds.every((feed) => feed.state === 'never')) return 'never';
    // A cold feed still sends its small copy, which is what tiles play.
    if (feeds.every((feed) => feed.state !== 'up' && feed.state !== 'cold'))
      return 'down';
    const [full, copy] =
      view === 'cam'
        ? [team.cam, team.cam_thumb]
        : [team.screen, team.screen_thumb];
    if (full.state === 'up' && copy.state === 'down') return 'copyLost';
  }
  return live ? null : 'resting';
}

/**
 * Whether a cut to `team` plays its full feed at once: with on-demand
 * feeds, the full feed of what the tile shows is up on the relay (warm);
 * a cold one shows its small copy first. Null where it does not apply: on-demand
 * is off, or the relay has not said.
 */
export function warmth(
  team: RelayTeam | undefined,
  view: WallView,
  onDemand: boolean,
): 'warm' | 'cold' | null {
  if (!onDemand || !team) return null;
  const full = view === 'cam' ? team.cam : team.screen;
  if (full.state === 'up') return 'warm';
  return full.state === 'cold' ? 'cold' : null;
}
