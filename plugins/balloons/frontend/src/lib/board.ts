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

/**
 * The balloons a move named that did not end where the runner meant them
 * to: another runner holds them or delivered them first.
 */
export function missedOutcomes(
  move: Move,
  outcomes: Outcome[],
  me: number,
): Outcome[] {
  return outcomes.filter((outcome) => {
    switch (move) {
      case 'claim':
        return !(outcome.state === 'claimed' && outcome.runner_id === me);
      case 'deliver':
        return outcome.state !== 'delivered' || outcome.runner_id !== me;
      case 'undeliver':
        // Undo hands the balloon back to whoever delivered it.
        return outcome.state !== 'claimed';
      case 'release':
      case 'retrieved':
        return outcome.state !== null;
    }
  });
}
