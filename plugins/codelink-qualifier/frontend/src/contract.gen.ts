// Written from the plugin's Rust types: change those, then run its tests with
// WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.

import type { ScoreboardPageBody } from '@broccoli/web-sdk/contest';

export type Advancement = {
  /**
   * Sorted by user ID, without assigning afternoon seeds.
   */
  direct_user_ids: Array<number>;
  /**
   * Ordered by score, then the time and ID of the last scoring submission.
   */
  reserve_user_ids: Array<number>;
  /**
   * Positive when organizers must fill the remaining places, e.g. by a playoff.
   */
  unfilled_slots: number;
  /**
   * Positive when more contestants qualified directly than there are
   * places, a conflict organizers must resolve: every direct qualifier is
   * listed, and no reserve advances.
   */
  over_capacity: number;
};

/**
 * The contest's rules and where it stands.
 */
export type ContestInfo = {
  phase: ContestStage;
  problem_count: number;
  /**
   * Zero disables the setup notice. The actual problem list comes from the contest.
   */
  expected_problem_count: number;
  slots_per_problem: number;
  /**
   * Point threshold. Retain the stored/API key for existing contest configs.
   */
  solves_to_qualify: number;
  advancement_slots: number;
  /**
   * Zero disables automatic polling, while manual refresh remains available.
   */
  scoreboard_refresh_seconds: number;
};

/**
 * The three stages of a contest that decide which results show: before its
 * start (or its activation), while it runs, and after its end.
 */
export type ContestStage = "before" | "during" | "after";

export type CreditStatus = "credited" | "slots_full" | "after_qualification" | "disqualified";

export type ProblemCell = {
  status: CreditStatus;
  /**
   * For staff only, who may open it.
   */
  submission_id?: number;
  time_seconds: number;
  slot: number | null;
};

export type ProblemSlots = {
  problem_id: number;
  label: string;
  points: number;
  remaining: number;
  /**
   * Position in this array is the awarded slot, starting at one.
   */
  awards: Array<SlotAward>;
};

export type QualificationVerdict = "pending" | "qualified";

/**
 * How a board orders its rows, by the name a request gives it.
 */
export type Ranking = "points" | "accepted";

export type SlotAward = {
  user_id: number;
  username: string;
  display_name: string;
  /**
   * For staff only, who may open it.
   */
  submission_id?: number;
  time_seconds: number;
};

export type Standing = {
  /**
   * The row's place under the board's [`Ranking`]; null for a disqualified
   * contestant, listed last.
   */
  rank: number | null;
  user_id: number;
  username: string;
  display_name: string;
  /**
   * Number of distinct credited problems, independent of their point values.
   */
  credited: number;
  score: number;
  accepted: number;
  /**
   * Direct qualification only; reserves are selected after the contest ends.
   * None means there are not enough possible points to qualify directly.
   */
  qualification_verdict: QualificationVerdict | null;
  /**
   * Only exposed for confirmed qualifiers; the exact time may still change.
   */
  qualified_at_seconds: number | null;
  problems: {
    [key in number]: ProblemCell
  };
  disqualified?: boolean;
  /**
   * Why, for viewers who may read every submission.
   */
  disqualified_reason?: string;
};

/**
 * The board in the ranking asked for.
 */
export type StandingsView = {
  phase: ContestStage;
  /**
   * Null until the contest has ended and every submission is judged.
   */
  advancement: Advancement | null;
  /**
   * The ranking the rows are in.
   */
  ranking: Ranking;
  problem_count: number;
  /**
   * Counts confirmed direct qualifiers only, excluding end-of-contest reserves.
   */
  qualified_count: number;
  pending_submissions: number;
  /**
   * Submissions standing as system errors to problems their contestant had
   * not solved by then: a rejudge of one may change the slots, so the
   * standings are not settled while there are any.
   */
  system_errors: number;
  problems: Array<ProblemSlots>;
  rows: Array<Standing>;
  /**
   * Zero disables the setup notice. The actual problem list comes from the contest.
   */
  expected_problem_count: number;
  slots_per_problem: number;
  /**
   * Point threshold. Retain the stored/API key for existing contest configs.
   */
  solves_to_qualify: number;
  advancement_slots: number;
  /**
   * Zero disables automatic polling, while manual refresh remains available.
   */
  scoreboard_refresh_seconds: number;
};

/** What each route answers with, and the body it reads. */
export interface Routes {
  'GET /api/plugins/codelink-qualifier/contests/{contest_id}/info': {
    answer: ContestInfo;
  };
  'GET /api/plugins/codelink-qualifier/contests/{contest_id}/standings': {
    answer: StandingsView & ScoreboardPageBody<StandingsView['rows'][number]>;
  };
}
