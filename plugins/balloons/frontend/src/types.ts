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

export interface Board {
  contest: {
    id: number;
    title: string;
    start_time: number;
    end_time: number;
    now: number;
  };
  settings: { enabled: boolean; hold_last_minutes: number };
  problems: Problem[];
  active: Balloon[];
  recent_delivered: Balloon[];
  delivered_count: number;
  delivered_by_team: Record<string, number[]>;
  teams: Record<string, Team>;
  unseated_count: number;
  unseated: Team[];
  participant_count: number;
  me: number;
}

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
