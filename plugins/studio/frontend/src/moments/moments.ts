// Suggested moments: what is worth cutting to now, read from the public board
// and run feeds alone, so a suggestion never names a result the public cannot
// see. Kept apart from React so it unit-tests; the director's console ranks
// them for a cut and the MC's tablet lists them as talking points.
import type { BoardFeed, BoardRow, RunFeed, Shot } from '../feed/types.ts';
import { type Gap, gapTo, isScored, placeOf } from '../standing.ts';

export type MomentKind =
  | 'first-solve'
  | 'new-leader'
  | 'freeze-soon'
  | 'about-to-pass'
  | 'judging'
  | 'submitted'
  | 'many-tries';

/** One suggestion: what happened, who it is about, and the shot for it. */
export interface Moment {
  /** Stable while the moment lasts, so a list keeps its rows. */
  id: string;
  kind: MomentKind;
  /** How much it is worth a cut; higher first. */
  weight: number;
  /** The team it is about, as the board names it. */
  team?: { userId: number; name: string; rank?: number };
  /** The problem it is about. */
  problem?: string;
  /** first-solve: when, in contest seconds. */
  atSeconds?: number;
  /** many-tries: how many rejected runs; about-to-pass: whom it passes. */
  tries?: number;
  passes?: string;
  /** freeze-soon: whole minutes until the board holds results back. */
  minutes?: number;
  shot: Shot;
}

/** How long a first solve or a new leader stays worth a cut. */
export const FRESH_SECONDS = 10 * 60;
/** How far ahead the freeze is announced. */
export const FREEZE_AHEAD_SECONDS = 5 * 60;
/** Tries on one problem that make a story. */
export const MANY_TRIES = 3;
/** Teams of each kind that a busy board may suggest at once. */
export const PER_KIND = 3;
/** How long a run stays news while it is judged, in contest seconds. */
export const JUDGING_FRESH_SECONDS = 2 * 60;
/** Ranks that count as the top of the board. */
const TOP_RANKS = 10;

/**
 * The order the kinds always come in, whatever else the board says, so the
 * director can predict the list: a weight only orders moments of one kind.
 */
const KIND_ORDER: readonly MomentKind[] = [
  'first-solve',
  'new-leader',
  'freeze-soon',
  'about-to-pass',
  'judging',
  'submitted',
  'many-tries',
];

const WEIGHT: Record<MomentKind, number> = {
  'first-solve': 100,
  'new-leader': 90,
  'freeze-soon': 85,
  'about-to-pass': 60,
  judging: 50,
  submitted: 50,
  'many-tries': 40,
};

const teamOf = (row: BoardRow) => ({
  userId: row.user_id,
  name: row.display_name,
  rank: placeOf(row),
});

/** A team placed in the top ranks; one with no result yet is not. */
const top = (row: BoardRow) => {
  const rank = placeOf(row);
  return rank !== undefined && rank <= TOP_RANKS ? 1 : 0;
};

/** Rows that rank: a disqualified team is no story. */
const ranked = (board: BoardFeed) =>
  board.rows.filter((row) => !row.disqualified);

/**
 * First solves the run feed has judged in the last `FRESH_SECONDS` of
 * contest time, newest first: one per problem.
 */
export function firstSolves(
  runs: RunFeed | null,
  elapsedSeconds: number,
): Moment[] {
  if (!runs) return [];
  const seen = new Set<string>();
  return runs.runs
    .filter(
      (run) =>
        run.first_solve &&
        run.accepted &&
        !run.disqualified &&
        elapsedSeconds - run.contest_seconds <= FRESH_SECONDS,
    )
    .sort((a, b) => b.contest_seconds - a.contest_seconds)
    .filter((run) => !seen.has(run.label) && seen.add(run.label))
    .map((run) => ({
      id: `first-solve:${run.label}`,
      kind: 'first-solve' as const,
      // Newer first solves first, by a point a minute.
      weight:
        WEIGHT['first-solve'] -
        Math.floor((elapsedSeconds - run.contest_seconds) / 60),
      team: { userId: run.user_id, name: run.display_name },
      problem: run.label,
      atSeconds: run.contest_seconds,
      shot: { scene: 'first-solve', params: { problem: run.label } },
    }));
}

/**
 * Teams with `MANY_TRIES` or more rejected runs on a problem they have not
 * solved: the top of the board first, then a run still being judged, then
 * the most tries. At most `PER_KIND`, one problem each.
 */
export function manyTries(board: BoardFeed): Moment[] {
  const found: Moment[] = [];
  for (const row of ranked(board)) {
    let story: { label: string; tries: number; pending: boolean } | null = null;
    for (const [j, cell] of row.cells.entries()) {
      const tries = cell.rejected ?? 0;
      const label = board.problems[j]?.label;
      if (cell.status === 'solved' || tries < MANY_TRIES || !label) continue;
      const pending = (cell.pending ?? 0) > 0;
      if (
        !story ||
        Number(pending) > Number(story.pending) ||
        (pending === story.pending && tries > story.tries)
      ) {
        story = { label, tries, pending };
      }
    }
    if (!story) continue;
    found.push({
      id: `many-tries:${row.user_id}:${story.label}`,
      kind: 'many-tries',
      weight:
        WEIGHT['many-tries'] +
        top(row) * 15 +
        (story.pending ? 10 : 0) +
        Math.min(story.tries, 10),
      team: teamOf(row),
      problem: story.label,
      tries: story.tries,
      shot: { scene: 'team', params: { team: row.user_id } },
    });
  }
  return found.sort((a, b) => b.weight - a.weight).slice(0, PER_KIND);
}

/**
 * Teams with a run being judged that, accepted, solve more than the team
 * just above them, which solves as many: the top of the board first. A
 * board that counts no solved problems (scores only) suggests none.
 */
export function aboutToPass(board: BoardFeed): Moment[] {
  const rows = ranked(board);
  const found: Moment[] = [];
  rows.forEach((row, i) => {
    const above = rows[i - 1];
    if (!above || row.solved === undefined || above.solved === undefined) {
      return;
    }
    if (row.solved !== above.solved) return;
    const j = row.cells.findIndex(
      (cell) => cell.status !== 'solved' && (cell.pending ?? 0) > 0,
    );
    const label = board.problems[j]?.label;
    if (j < 0 || !label) return;
    found.push({
      id: `about-to-pass:${row.user_id}`,
      kind: 'about-to-pass',
      weight: WEIGHT['about-to-pass'] + top(row) * 20,
      team: teamOf(row),
      problem: label,
      passes: above.display_name,
      shot: { scene: 'team', params: { team: row.user_id } },
    });
  });
  return found.sort((a, b) => b.weight - a.weight).slice(0, PER_KIND);
}

/**
 * Top-of-the-board teams with a run in the last `JUDGING_FRESH_SECONDS`
 * still waiting for its result: the best placed first, one run each, at
 * most `PER_KIND`. While the run feed holds results back the moment is
 * `submitted`, which names no verdict, since every run in the freeze waits.
 */
export function judging(
  runs: RunFeed | null,
  board: BoardFeed,
  elapsedSeconds: number,
): Moment[] {
  if (!runs) return [];
  const rows = new Map(ranked(board).map((row) => [row.user_id, row]));
  const kind = runs.held_back ? ('submitted' as const) : ('judging' as const);
  const seen = new Set<number>();
  const found: Moment[] = [];
  for (const run of [...runs.runs].sort(
    (a, b) => b.contest_seconds - a.contest_seconds,
  )) {
    const row = rows.get(run.user_id);
    if (
      run.status !== 'pending' ||
      run.disqualified ||
      !row ||
      !top(row) ||
      elapsedSeconds - run.contest_seconds > JUDGING_FRESH_SECONDS ||
      seen.has(run.user_id)
    ) {
      continue;
    }
    seen.add(run.user_id);
    found.push({
      id: `${kind}:${run.id}`,
      kind,
      // Better placed teams first, by a point a place.
      weight: WEIGHT[kind] + TOP_RANKS - (placeOf(row) ?? TOP_RANKS),
      team: teamOf(row),
      problem: run.label,
      atSeconds: run.contest_seconds,
      shot: { scene: 'team', params: { team: run.user_id } },
    });
  }
  return found.sort((a, b) => b.weight - a.weight).slice(0, PER_KIND);
}

/** The freeze, while it is no more than `FREEZE_AHEAD_SECONDS` away. */
export function freezeSoon(
  board: BoardFeed,
  elapsedSeconds: number,
): Moment | null {
  const at = board.holds_from_seconds;
  if (at === undefined || board.held_back) return null;
  const left = at - elapsedSeconds;
  if (left <= 0 || left > FREEZE_AHEAD_SECONDS) return null;
  return {
    id: 'freeze-soon',
    kind: 'freeze-soon',
    weight: WEIGHT['freeze-soon'],
    minutes: Math.ceil(left / 60),
    shot: { scene: 'board', params: {} },
  };
}

/** The team on top of the board, if one team alone is. */
export function leaderOf(board: BoardFeed | null): BoardRow | null {
  if (!board) return null;
  const rows = ranked(board);
  const first = rows[0];
  if (!first || first.rank !== 1) return null;
  return rows[1]?.rank === 1 ? null : first;
}

/** A leader the page saw take the top, and when. */
export interface LeaderChange {
  userId: number;
  name: string;
  atSeconds: number;
}

/**
 * The leader change to remember after reading `board` at `elapsedSeconds`:
 * `last` is the leader the page saw before (`undefined` before its first
 * read, so the leader it opens on is no news), `change` the change it
 * remembers.
 */
export function nextLeader(
  last: number | null | undefined,
  change: LeaderChange | null,
  board: BoardFeed,
  elapsedSeconds: number,
): { last: number | null; change: LeaderChange | null } {
  const leader = leaderOf(board);
  const now = leader?.user_id ?? null;
  if (last === undefined || now === last || leader === null) {
    return { last: now, change };
  }
  return {
    last: now,
    change: {
      userId: leader.user_id,
      name: leader.display_name,
      atSeconds: elapsedSeconds,
    },
  };
}

/**
 * Every moment worth a cut now, best first: the stories the board and runs
 * tell, and a leader change the page saw while it lasts.
 */
export function moments({
  board,
  runs,
  elapsedSeconds,
  leaderChange,
}: {
  board: BoardFeed | null;
  runs: RunFeed | null;
  elapsedSeconds: number;
  leaderChange: LeaderChange | null;
}): Moment[] {
  const found: Moment[] = [...firstSolves(runs, elapsedSeconds)];
  if (
    leaderChange &&
    elapsedSeconds - leaderChange.atSeconds <= FRESH_SECONDS &&
    leaderOf(board)?.user_id === leaderChange.userId
  ) {
    found.push({
      id: `new-leader:${leaderChange.userId}`,
      kind: 'new-leader',
      weight: WEIGHT['new-leader'],
      team: { userId: leaderChange.userId, name: leaderChange.name, rank: 1 },
      atSeconds: leaderChange.atSeconds,
      shot: { scene: 'team', params: { team: leaderChange.userId } },
    });
  }
  if (board) {
    const freeze = freezeSoon(board, elapsedSeconds);
    if (freeze) found.push(freeze);
    found.push(
      ...aboutToPass(board),
      ...judging(runs, board, elapsedSeconds),
      ...manyTries(board),
    );
  }
  // A team in two stories keeps its better one.
  const teams = new Set<number>();
  return found
    .sort(
      (a, b) =>
        KIND_ORDER.indexOf(a.kind) - KIND_ORDER.indexOf(b.kind) ||
        b.weight - a.weight ||
        a.id.localeCompare(b.id),
    )
    .filter((moment) => {
      const team = moment.team?.userId;
      if (team === undefined || moment.kind === 'first-solve') return true;
      if (teams.has(team)) return false;
      teams.add(team);
      return true;
    });
}

/** What the MC can add to a moment from the public board. */
export interface MomentContext {
  /** first-solve, new-leader: contest seconds it happened at. */
  atSeconds?: number;
  /** The team's place now. */
  rank?: number;
  /** The team just above, and how far, in the board's own terms. */
  above?: { name: string; gap: Gap };
  /**
   * The problem's teams solved (full marks, where the contest scores) and
   * tried on the public board.
   */
  problem?: { label: string; solved: number; tried: number; scored: boolean };
}

/**
 * The facts around `moment` on `board`: when it happened, where its team
 * stands and how far the team above is, and how the problem goes for
 * everyone. Only what the public board shows.
 */
export function contextOf(
  moment: Moment,
  board: BoardFeed | null,
): MomentContext {
  const context: MomentContext = {};
  if (moment.atSeconds !== undefined) context.atSeconds = moment.atSeconds;
  if (!board) return context;
  const rows = ranked(board);
  const scored = isScored(board);
  const index = moment.team
    ? rows.findIndex((row) => row.user_id === moment.team?.userId)
    : -1;
  const row = rows[index];
  if (row) {
    const place = placeOf(row);
    if (place !== undefined) context.rank = place;
    const above = rows[index - 1];
    if (above) {
      context.above = {
        name: above.display_name,
        gap: gapTo(row, above, scored),
      };
    }
  }
  const j = board.problems.findIndex((p) => p.label === moment.problem);
  const label = board.problems[j]?.label;
  if (label !== undefined) {
    let solved = 0;
    let tried = 0;
    for (const each of board.rows) {
      const cell = each.cells[j];
      if (!cell || cell.status === 'untried') continue;
      tried += 1;
      if (cell.status === 'solved') solved += 1;
    }
    context.problem = { label, solved, tried, scored };
  }
  return context;
}
