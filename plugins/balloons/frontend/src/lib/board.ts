import type {
  Balloon,
  Board,
  Item,
  Line,
  Mine,
  Move,
  Outcome,
  Page,
  Problem,
  SharedBoard,
  TeamCard,
} from '../types.ts';
import { PALETTE } from './palette.ts';

/**
 * The page's board: the one every runner shares, with what the caller
 * carries. The shared counts already hold the caller's balloons in `out` and
 * `fetch`; `mine` and `mine_revoked` say which of those are theirs.
 */
export function withMine(board: SharedBoard, mine: Mine): Board {
  return {
    ...board,
    counts: {
      ...board.counts,
      mine: mine.mine,
      mine_revoked: mine.mine_revoked,
    },
    pickup: mine.pickup,
    me: mine.me,
  };
}

export function sameItem(a: Item, b: Item): boolean {
  return a.user_id === b.user_id && a.problem_id === b.problem_id;
}

export function itemOf(balloon: Balloon): Item {
  return { user_id: balloon.user_id, problem_id: balloon.problem_id };
}

/** Whole minutes from `since` to `now`, both epoch seconds. */
export function minutesSince(since: number | null, now: number): number {
  if (since === null) return 0;
  return Math.max(0, Math.floor((now - since) / 60));
}

/** Minutes a balloon may wait before its row asks for attention. */
export const WAIT_WARN_MINUTES = 5;
export const WAIT_LATE_MINUTES = 10;

/** How urgent a wait of `minutes` reads. */
export function waitTone(minutes: number): 'ok' | 'warn' | 'late' {
  if (minutes >= WAIT_LATE_MINUTES) return 'late';
  if (minutes >= WAIT_WARN_MINUTES) return 'warn';
  return 'ok';
}

function isTeamCard(row: TeamCard | Line): row is TeamCard {
  return 'balloons' in row;
}

/**
 * `page` without `items`, as a tap shows before the server answers: a card
 * loses those balloons and goes once it has none, a line goes. Every move
 * takes a balloon off the list it was tapped on, so this holds for each.
 */
export function dropItems<T extends TeamCard | Line>(
  page: Page<T>,
  items: Item[],
): Page<T> {
  if (items.length === 0) return page;
  const named = (b: Item) => items.some((item) => sameItem(item, b));
  const data: T[] = [];
  for (const row of page.data) {
    if (isTeamCard(row)) {
      const balloons = row.balloons.filter((b) => !named(b));
      if (balloons.length === row.balloons.length) data.push(row);
      else if (balloons.length > 0) data.push({ ...row, balloons });
    } else if (!named(row)) {
      data.push(row);
    }
  }
  const gone = page.data.length - data.length;
  if (gone === 0 && data.every((row, i) => row === page.data[i])) return page;
  return {
    data,
    pagination: {
      ...page.pagination,
      total: Math.max(0, page.pagination.total - gone),
    },
  };
}

/**
 * Problems that share a balloon color, each group in problem order: runners
 * tell those balloons apart by the label alone.
 */
export function colorClashes(problems: Problem[]): Problem[][] {
  const byColor = new Map<string, Problem[]>();
  for (const problem of problems) {
    if (!problem.color) continue;
    const key = problem.color.toLowerCase();
    const group = byColor.get(key);
    if (group) group.push(problem);
    else byColor.set(key, [problem]);
  }
  return [...byColor.values()].filter((group) => group.length > 1);
}

/** One problem's balloon as a draft sets it. */
export type ColorDraft = Pick<Problem, 'color' | 'color_name'>;

/**
 * `problems` with the unsaved colors of `draft` over them, and which of those
 * change anything: a color someone else set meanwhile shows and stands.
 */
export function withDraft(
  problems: Problem[],
  draft: ReadonlyMap<number, ColorDraft>,
): { shown: Problem[]; edited: Problem[] } {
  const edited: Problem[] = [];
  const shown = problems.map((saved) => {
    const own = draft.get(saved.problem_id);
    if (
      !own ||
      (own.color === saved.color &&
        (own.color_name ?? '') === (saved.color_name ?? ''))
    ) {
      return saved;
    }
    const mine = { ...saved, ...own };
    edited.push(mine);
    return mine;
  });
  return { shown, edited };
}

/** The balloon settings of a contest, as the board tells them. */
export type Settings = SharedBoard['settings'];

/** Settings this page saved, and when, by the database's clock. */
export interface SavedSettings {
  settings: Settings;
  /** Epoch seconds. */
  at: number;
}

/** How long after a save a board may still have read what stood before it. */
const SAVE_SETTLES_SECS = 1;

/**
 * The settings to show and to change from: the board's, or what this page
 * saved while the board is behind the save, as a kept or shared answer is. A
 * board read well after the save stands, since someone else has saved since.
 */
export function settingsShown(
  board: Pick<SharedBoard, 'contest' | 'settings'>,
  saved: SavedSettings | null,
): Settings {
  const read = board.settings;
  if (!saved || board.contest.now > saved.at + SAVE_SETTLES_SECS) return read;
  const { settings } = saved;
  const has =
    read.enabled === settings.enabled &&
    read.hold_last_minutes === settings.hold_last_minutes &&
    read.hold_saved === settings.hold_saved;
  return has ? read : settings;
}

/** The entry of `rooms` that is `room`, trimmed and ignoring case. */
export function roomIn(rooms: string[], room: string): string | undefined {
  const key = (r: string) => r.trim().toLowerCase();
  return rooms.find((r) => key(r) === key(room));
}

/** The palette colors no problem has yet, in palette order. */
export function freeColors(problems: Problem[]): string[] {
  const used = new Set(problems.map((p) => p.color?.toLowerCase()));
  return PALETTE.map((c) => c.hex).filter((hex) => !used.has(hex));
}

/**
 * The balloons a move named that did not end where the runner meant them
 * to: another runner holds them or delivered them first. A forced delivery
 * is one another runner made, which stays theirs.
 */
export function missedOutcomes(
  move: Move,
  outcomes: Outcome[],
  me: number,
  force = false,
): Outcome[] {
  return outcomes.filter((outcome) => {
    switch (move) {
      case 'claim':
        return !(outcome.state === 'claimed' && outcome.runner_id === me);
      case 'deliver':
        return (
          outcome.state !== 'delivered' || (!force && outcome.runner_id !== me)
        );
      case 'undeliver':
        // Undo hands the balloon back to whoever delivered it.
        return outcome.state !== 'claimed';
      case 'release':
      case 'retrieved':
        return outcome.state !== null;
    }
  });
}
