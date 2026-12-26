// Written from the plugin's Rust types: change those, then run its tests with
// WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.

import type { ScoreboardPageBody } from '@broccoli/web-sdk/contest';

/**
 * One try in a team's cell, as the cell's list of tries draws it.
 */
export type Attempt = {
  /**
   * The contest minute it was made in, on the team's own clock, as a
   * solve's time on the board.
   */
  minute: number;
  result: AttemptResult;
  /**
   * The judged verdict; absent while the result is pending.
   */
  verdict?: string;
  /**
   * Whether the try counts toward the cell: a rejected try before the
   * first solve that the contest counts (`is_penalty_attempt`), or the
   * first solve itself. Always false while pending.
   */
  counts: boolean;
  /**
   * For organizers only, who may open the submission.
   */
  submission_id?: number;
};

/**
 * What one try on a problem shows in a team's cell's list of tries.
 */
export type AttemptResult = "accepted" | "rejected" | "pending";

/**
 * Which part of a step a press showed, as the presenter's beats split them.
 */
export type Beat = "arm" | "resolve" | "finalize" | "award";

/**
 * Where the ceremony on air stands, as the server last took it.
 */
export type CeremonyStatus = {
  presenter: string;
  seq: number;
  spot: Spot;
  medals: Medals;
  /**
   * The board as it stands now differs from the one on air: a rejudge
   * since the start.
   */
  board_changed: boolean;
};

/**
 * A presenter's write to the ceremony.
 */
export type CeremonyWrite = {
  "action": "start";
  presenter: string;
  seq: number;
  spot: Spot;
  medals: Medals;
  take_over?: boolean;
  restart?: boolean;
} | {
  "action": "move";
  presenter: string;
  seq: number;
  spot: Spot;
  take_over?: boolean;
} | {
  "action": "stop";
  presenter: string;
  take_over?: boolean;
};

/**
 * The contest's rules its pages explain.
 */
export type ContestInfo = {
  penalty_minutes: number;
  count_compile_error: boolean;
  show_test_details: boolean;
  /**
   * Minutes before the end the board freezes; 0 for no freeze.
   */
  freeze_minutes: number;
};

/**
 * The three stages of a contest that decide which results show: before its
 * start (or its activation), while it runs, and after its end.
 */
export type ContestStage = "before" | "during" | "after";

/**
 * The presenter driving the ceremony and its last write.
 */
export type Cursor = {
  /**
   * The presenter's window, which names itself when it opens.
   */
  presenter: string;
  /**
   * The presenter's own count of its writes: a later write has a larger
   * one, whichever way it moves.
   */
  seq: number;
  spot: Spot;
};

/**
 * One team's row on the frozen board the ceremony starts from.
 */
export type InitialRow = {
  /**
   * Index of the team in the teams the ceremony was computed for.
   */
  team: number;
  score: Score;
  /**
   * One cell per problem, in the contest's order; `None` for a problem
   * never tried.
   */
  cells: Array<ProblemCell | null>;
};

/**
 * How many places each award goes to, from the top: the first `gold`
 * places, then `silver`, then `bronze`.
 */
export type Medals = {
  gold: number;
  silver: number;
  bronze: number;
};

/**
 * A problem a board's viewer may open.
 */
export type NamedProblem = {
  id: number;
  title: string;
};

/**
 * Where a write left the ceremony; null once it stopped.
 */
export type OnAir = {
  ceremony: Cursor | null;
};

/**
 * A team taking part, as the ceremony started with it.
 */
export type PinnedTeam = {
  user_id: number;
  username: string;
  display_name: string;
};

/**
 * One team's cell for one problem, as a board draws it.
 */
export type ProblemCell = {
  attempts: number;
  solved: boolean;
  time?: number;
  penalty?: number;
  first_solve?: boolean;
  /**
   * Tries on a not-yet-solved problem whose result the viewer is not
   * shown: other teams' tries made during the freeze, whatever their
   * result, and any try still awaiting one (`compute_pending`). The
   * board shows "?". Absent when there are none.
   */
  pending?: number;
};

/**
 * How many teams solved and how many tried one problem, as the board's
 * summary row under the problem letters draws it ("solved / tried").
 */
export type ProblemStat = {
  solved: number;
  attempted: number;
};

/**
 * The awards ceremony: the frozen board and every step that turns it into
 * the final one. While one is on air, the board and steps it started from.
 */
export type ResolverView = {
  /**
   * Whether contestants already see the final board.
   */
  revealed: boolean;
  /**
   * Whether a result may still change: a submission is still being judged
   * or rejudged, so the ceremony would not end on the final board.
   */
  judging: boolean;
  /**
   * The freeze window's key, not an instant to show: the window's
   * scheduled start, unmoved by pauses or start offsets. The ceremony
   * fingerprints its steps with it, so a changed window starts a new
   * ceremony.
   */
  frozen_since_ms: number;
  penalty_minutes: number;
  problem_labels: Array<string>;
  /**
   * The teams `initial` and `steps` name by index.
   */
  teams: Array<PinnedTeam>;
  initial: Array<InitialRow>;
  steps: Array<Step>;
  /**
   * The ceremony on air, while one runs.
   */
  ceremony: CeremonyStatus | null;
};

export type Revealed = {
  revealed: boolean;
};

/**
 * A team's standing on a board, ordered better first by the ICPC ranking
 * rules (World Finals rules, CCS specification, DOMjudge): more problems
 * solved, then less penalty time, then the earlier time of the last
 * accepted submission, then of the one before it, and so on. Solve times
 * compare in whole minutes from the contest start, the granularity the
 * board shows, so a viewer can check every place from the board itself.
 * Teams equal in all of these share a rank.
 */
export type Score = {
  solved: number;
  penalty: number;
  /**
   * The minute of each solve, latest first.
   */
  solve_minutes_latest_first: Array<number>;
};

/**
 * Where the ceremony stands.
 */
export type Spot = {
  "at": "start"
} | {
  "at": "beat";
  step: number;
  beat: Beat;
} | {
  "at": "end"
};

/**
 * One team's row of the board, as `/standings` serves it.
 */
export type StandingsEntry = {
  /**
   * Null on a board of the viewer's own row only, and for a disqualified
   * team.
   */
  rank: number | null;
  user_id: number;
  username: string;
  display_name: string;
  /**
   * The people the team's account stands for, in roster order.
   */
  members?: Array<string>;
  /**
   * The school or organisation the team comes from.
   */
  organization?: string;
  /**
   * The team's name where its full one does not fit.
   */
  short_name?: string;
  /**
   * The content hashes of the team's school logo and photo.
   */
  logo_hash?: string;
  photo_hash?: string;
  solved: number;
  penalty: number;
  problems: {
    [key in string]: ProblemCell
  };
  /**
   * The team is disqualified: shown, unranked, counted nowhere.
   */
  disqualified?: boolean;
  /**
   * Why, for organizers only.
   */
  disqualified_reason?: string;
};

/**
 * The board as the viewer reads it.
 */
export type StandingsView = {
  phase: ContestStage;
  /**
   * Whether the board may still change: the contest runs, a submission is
   * still being judged, or a frozen board awaits its reveal. The board
   * polls while it does.
   */
  live: boolean;
  /**
   * Whether this viewer's board is frozen.
   */
  frozen: boolean;
  /**
   * When this viewer's board froze, in epoch milliseconds; null unless it
   * is frozen. On the contest's clock: a pause before the freeze moves it.
   */
  frozen_since_ms: number | null;
  /**
   * Whether an organizer has revealed the final board.
   */
  revealed: boolean;
  /**
   * For organizers, while the board is frozen and not yet revealed, so
   * the freeze is never lifted early.
   */
  can_reveal: boolean;
  /**
   * On an organizer's live board while contestants read a frozen one: when
   * their board froze, in epoch milliseconds. On the contest's clock: a
   * pause before the freeze moves it.
   */
  contestants_frozen_since_ms: number | null;
  penalty_minutes: number;
  problem_labels: Array<string>;
  /**
   * The problems behind `problem_labels`, in the same order, for a viewer
   * who may open them; null for any other (`board_feed::names_problems`).
   */
  problems: Array<NamedProblem> | null;
  /**
   * Whether `rows` holds every team, rather than only the viewer's own row
   * (or nothing, for a viewer with none).
   */
  full_board: boolean;
  /**
   * Per problem label, the teams that solved it and the teams that tried
   * it, over the whole board as this viewer sees it. Null unless
   * `full_board`.
   */
  problem_stats: {
    [key in string]: ProblemStat
  } | null;
  /**
   * Whether this viewer may open a cell's tries (`tries_shown`).
   */
  tries_shown: boolean;
  /**
   * In board order.
   */
  rows: Array<StandingsEntry>;
};

/**
 * One step of the ceremony.
 */
export type Step = {
  "kind": "reveal";
  team: number;
  problem: number;
  from: number;
  to: number;
  cell: ProblemCell | null;
  score: Score;
} | {
  "kind": "finalize";
  team: number;
  position: number;
  rank: number;
};

/**
 * Every try one team made on one problem, as this viewer's board shows them.
 */
export type TeamAttempts = {
  user_id: number;
  username: string;
  display_name: string;
  members: Array<string>;
  label: string;
  /**
   * Whether the viewer's board is frozen, so tries since the freeze are
   * pending.
   */
  frozen: boolean;
  penalty_minutes: number;
  /**
   * Oldest first.
   */
  attempts: Array<Attempt>;
};

/** What each route answers with, and the body it reads. */
export interface Routes {
  'GET /api/plugins/icpc/contests/{contest_id}/standings': {
    answer: StandingsView & ScoreboardPageBody<StandingsView['rows'][number]>;
  };
  'GET /api/plugins/icpc/contests/{contest_id}/attempts/{user_id}/{label}': {
    answer: TeamAttempts;
  };
  'GET /api/plugins/icpc/contests/{contest_id}/info': {
    answer: ContestInfo;
  };
  'POST /api/plugins/icpc/contests/{contest_id}/reveal': {
    answer: Revealed;
  };
  'POST /api/plugins/icpc/contests/{contest_id}/ceremony': {
    answer: OnAir;
    body: CeremonyWrite;
  };
  'GET /api/plugins/icpc/contests/{contest_id}/resolver': {
    answer: ResolverView;
  };
}
