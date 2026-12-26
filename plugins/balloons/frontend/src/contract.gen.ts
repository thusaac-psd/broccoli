// Written from the plugin's Rust types: change those, then run its tests with
// WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.

/** What the plugin holds its callers to. */
export const LIMITS = {
  MAX_COLOR_NAME_CHARS: 24,
  PER_PAGE: 20,
} as const;

/**
 * One balloon on the board.
 */
export type Balloon = {
  user_id: number;
  problem_id: number;
  state: State;
  /**
   * Epoch seconds; none when the solve no longer stands.
   */
  solved_at: number | null;
  first_solve: boolean;
  runner_id: number | null;
  runner_name: string | null;
  claimed_at: number | null;
  delivered_at: number | null;
};

/**
 * What every view of the page needs, without the lists themselves.
 */
export type Board = {
  contest: BoardContest;
  settings: Settings;
  problems: Array<Problem>;
  rooms: Array<string>;
  /**
   * Every runner's view: what anyone carries counts as `out`, and
   * `mine` and `mine_revoked` are 0; [`Mine`] has the caller's own.
   */
  counts: Counts;
  /**
   * When the hold window opens, epoch seconds, if there is one.
   */
  hold_from: number | null;
  participant_count: number;
  unseated_count: number;
  /**
   * The first few contestants with no seat, by name.
   */
  unseated: Array<string>;
  /**
   * Contestants with a seat but no room, in a contest that has rooms:
   * their balloons show in every room.
   */
  roomless_count: number;
  /**
   * The first few of them, by name.
   */
  roomless: Array<string>;
};

export type BoardContest = {
  id: number;
  title: string;
  now: number;
};

/**
 * One problem's balloon color, as organizers set it.
 */
export type ColorEntry = {
  problem_id: number;
  /**
   * `None` takes the problem's color away.
   */
  color: string | null;
  color_name: string;
};

export type ColorsRequest = {
  colors: Array<ColorEntry>;
};

/**
 * The contest's problems with their new colors.
 */
export type ColorsSet = {
  problems: Array<Problem>;
};

/**
 * How many balloons each view holds. Queue and held count the chosen room
 * only; fetching back counts every room, since a team removed from the
 * contest sits in none.
 */
export type Counts = {
  waiting: number;
  waiting_teams: number;
  held: number;
  mine: number;
  fetch: number;
  /**
   * Of `fetch`, the balloons the caller took and never handed over: they
   * left the caller's list, and go back to the desk.
   */
  mine_revoked: number;
  out: number;
  delivered: number;
};

/**
 * Why a balloon's solve no longer counts.
 */
export type FetchReason = "solve_gone" | "team_removed" | "team_disqualified" | "problem_removed";

/**
 * One balloon: a contestant and a problem. Ordered by contestant, then
 * problem: the order every move locks its balloons in.
 */
export type Item = {
  user_id: number;
  problem_id: number;
};

/**
 * One balloon with the team it goes to.
 */
export type Line = {
  team: Team | null;
  /**
   * Why it is to fetch back; none for a balloon whose solve stands.
   */
  reason: FetchReason | null;
  /**
   * Its problem, with an empty label, when the contest no longer has it.
   */
  removed_problem: Problem | null;
  user_id: number;
  problem_id: number;
  state: State;
  /**
   * Epoch seconds; none when the solve no longer stands.
   */
  solved_at: number | null;
  first_solve: boolean;
  runner_id: number | null;
  runner_name: string | null;
  claimed_at: number | null;
  delivered_at: number | null;
};

/**
 * The views of the board that list single balloons.
 */
export type LineView = "out" | "fetch" | "delivered";

/**
 * What the caller carries: the part of the board that is theirs alone, read
 * on its own so the rest is computed once for every runner.
 */
export type Mine = {
  /**
   * The caller, so the page knows which claims are theirs.
   */
  me: number;
  /**
   * Balloons the caller carries whose solve stands.
   */
  mine: number;
  /**
   * Balloons the caller carries whose solve no longer stands: they go
   * back to the desk.
   */
  mine_revoked: number;
  /**
   * The balloons the caller carries, by problem, in problem order.
   */
  pickup: Array<Pickup>;
};

export type MoveRequest = {
  items: Array<Item>;
  /**
   * Deliver, or put back, a balloon another runner holds.
   */
  force: boolean;
};

/**
 * Where the balloons of a move stand after it.
 */
export type Moved = {
  items: Array<Outcome>;
};

/**
 * Where a balloon stands after a move.
 */
export type Outcome = {
  user_id: number;
  problem_id: number;
  /**
   * `None` when no runner holds it.
   */
  state: Taken | null;
  runner_id: number | null;
  runner_name: string | null;
};

/**
 * One page of a list, in the shape the host's lists read.
 */
export type Page<T> = {
  data: Array<T>;
  pagination: Pagination;
};

/**
 * Where a page sits in its list. A page past the end reads as the last one.
 */
export type Pagination = {
  page: number;
  per_page: number;
  total: number;
  total_pages: number;
};

/**
 * How many balloons of one problem a runner fetches from the desk.
 */
export type Pickup = {
  problem_id: number;
  count: number;
};

export type Problem = {
  problem_id: number;
  label: string;
  title: string;
  color: string | null;
  color_name: string | null;
};

/**
 * The order of the queue.
 */
export type QueueSort = "wait" | "seat";

export type Settings = {
  enabled: boolean;
  hold_last_minutes: number;
  /**
   * Whether the contest saved its hold: one that did not reads the
   * default, which follows the contest's length.
   */
  hold_saved: boolean;
};

/**
 * Where a balloon stands, as runners see it.
 */
export type State = "waiting" | "held" | "claimed" | "delivered" | "revoked";

export type Summary = {
  enabled: boolean;
  waiting: number;
  mine: number;
};

/**
 * What a runner did with a balloon, as `balloon.state` stores it.
 */
export type Taken = "claimed" | "delivered";

/**
 * A team as a card shows it.
 */
export type Team = {
  username: string;
  display_name: string;
  room: string | null;
  seat: string | null;
};

/**
 * One team's balloons that go to its desk together.
 */
export type TeamCard = {
  user_id: number;
  team: Team | null;
  balloons: Array<Balloon>;
  /**
   * The earliest solve on the card, epoch seconds.
   */
  oldest: number | null;
  /**
   * The problems the team has a balloon for already.
   */
  has: Array<number>;
};

/**
 * The views of the board that list teams.
 */
export type TeamView = "queue" | "mine";

/** What each route answers with, and the body it reads. */
export interface Routes {
  'GET /api/plugins/balloons/contests/{contest_id}/board': {
    answer: Board;
  };
  'GET /api/plugins/balloons/contests/{contest_id}/mine': {
    answer: Mine;
  };
  'GET /api/plugins/balloons/contests/{contest_id}/teams': {
    answer: Page<TeamCard>;
  };
  'GET /api/plugins/balloons/contests/{contest_id}/balloons': {
    answer: Page<Line>;
  };
  'GET /api/plugins/balloons/contests/{contest_id}/summary': {
    answer: Summary;
  };
  'POST /api/plugins/balloons/contests/{contest_id}/claim': {
    answer: Moved;
    body: MoveRequest;
  };
  'POST /api/plugins/balloons/contests/{contest_id}/release': {
    answer: Moved;
    body: MoveRequest;
  };
  'POST /api/plugins/balloons/contests/{contest_id}/deliver': {
    answer: Moved;
    body: MoveRequest;
  };
  'POST /api/plugins/balloons/contests/{contest_id}/undeliver': {
    answer: Moved;
    body: MoveRequest;
  };
  'POST /api/plugins/balloons/contests/{contest_id}/retrieved': {
    answer: Moved;
    body: MoveRequest;
  };
  'POST /api/plugins/balloons/contests/{contest_id}/colors': {
    answer: ColorsSet;
    body: ColorsRequest;
  };
}
