/** Where a balloon stands (the plugin's `handlers::State`). */
export type BalloonState =
  | 'waiting'
  | 'held'
  | 'claimed'
  | 'delivered'
  | 'revoked';

export interface Balloon {
  user_id: number;
  problem_id: number;
  state: BalloonState;
  /** Epoch seconds; null when the solve no longer stands. */
  solved_at: number | null;
  first_solve: boolean;
  runner_id: number | null;
  runner_name: string | null;
  claimed_at: number | null;
  delivered_at: number | null;
}

export interface Team {
  username: string;
  display_name: string;
  room: string | null;
  seat: string | null;
}

export interface Problem {
  problem_id: number;
  label: string;
  title: string;
  color: string | null;
  color_name: string | null;
}

/** How many balloons each view holds (the plugin's `handlers::Counts`). */
export interface Counts {
  waiting: number;
  waiting_teams: number;
  held: number;
  mine: number;
  fetch: number;
  /** Of `fetch`, what the caller took and never handed over. */
  mine_revoked: number;
  out: number;
  delivered: number;
}

/**
 * The board every runner of a room shares (the plugin's `handlers::Board`):
 * what anyone carries counts as `out`, and `mine` and `mine_revoked` are 0.
 */
export interface SharedBoard {
  contest: {
    id: number;
    title: string;
    now: number;
  };
  settings: { enabled: boolean; hold_last_minutes: number };
  problems: Problem[];
  rooms: string[];
  counts: Counts;
  /** When the hold window opens, epoch seconds. */
  hold_from: number | null;
  participant_count: number;
  unseated_count: number;
  /** The first few contestants with no seat. */
  unseated: string[];
}

/** What the caller carries (the plugin's `handlers::Mine`). */
export interface Mine {
  me: number;
  mine: number;
  mine_revoked: number;
  /** The balloons the caller carries, by problem. */
  pickup: { problem_id: number; count: number }[];
}

/** What every view of the page needs: the shared board with the caller's own. */
export interface Board extends SharedBoard {
  pickup: Mine['pickup'];
  me: number;
}

/** One team's balloons that go to its desk together. */
export interface TeamCard {
  user_id: number;
  team: Team | null;
  balloons: Balloon[];
  /** The earliest solve on the card, epoch seconds. */
  oldest: number | null;
  /** Problems the team has a balloon for already. */
  has: number[];
}

/** One balloon with the team it goes to. */
export interface Line extends Balloon {
  team: Team | null;
}

export interface Pagination {
  page: number;
  per_page: number;
  total: number;
  total_pages: number;
}

export interface Page<T> {
  data: T[];
  pagination: Pagination;
}

export type TeamView = 'queue' | 'mine';
export type LineView = 'out' | 'fetch' | 'delivered';

export interface Summary {
  enabled: boolean;
  waiting: number;
  mine: number;
}

export interface Item {
  user_id: number;
  problem_id: number;
}

/** Where a balloon stands after a move. */
export interface Outcome extends Item {
  state: 'claimed' | 'delivered' | null;
  runner_id: number | null;
  runner_name: string | null;
}

export type Move = 'claim' | 'release' | 'deliver' | 'undeliver' | 'retrieved';

export interface ColorEntry {
  problem_id: number;
  color: string;
  color_name: string;
}
