// Written from the plugin's Rust types: change those, then run its tests with
// WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.

import type { ScoreboardPageBody } from '@broccoli/web-sdk/contest';

export type BoardColumn = {
  problem_id: number;
  label: string;
};

/**
 * The contest's settings its pages explain.
 */
export type ContestInfo = {
  scoring_mode: ScoringMode;
  feedback_level: FeedbackLevel;
  scoreboard_visibility: ScoreboardVisibility;
  scoreboard_tiebreaker: ScoreboardTiebreaker;
  token_mode: TokenMode;
};

/**
 * The three stages of a contest that decide which results show: before its
 * start (or its activation), while it runs, and after its end.
 */
export type ContestStage = "before" | "during" | "after";

export type FeedbackLevel = "full" | "subtask_scores" | "total_only" | "none";

export type ProblemScore = {
  problem_id: number;
  score: number;
  /**
   * The maximum this cell's score was judged against.
   */
  max_score: number;
  /**
   * Whether the participant has a judged submission to the problem: a
   * cell of 0 they tried is rejected, one they did not is untried.
   */
  tried: boolean;
};

export type RankEntry = {
  /**
   * Null on a board restricted to the viewer's own row, which cannot
   * place that row among the others, and on a board without scores.
   */
  rank: number | null;
  user_id: number;
  username: string;
  display_name: string;
  /**
   * Absent, with the time, when the viewer's feedback level shows no
   * total, and for a contestant whose score cannot be decided.
   */
  total_score?: number;
  total_time_seconds?: number;
  /**
   * Absent when the viewer's feedback level shows no problem's score.
   */
  problems?: Array<ProblemScore>;
  /**
   * The contestant is disqualified: shown with their scores, last and
   * unranked, so those below them move up.
   */
  disqualified?: boolean;
  /**
   * Why, for viewers who may read every submission.
   */
  disqualified_reason?: string;
};

export type ScoreboardTiebreaker = "equal_rank" | "sum_score_time" | "max_score_time";

/**
 * The scoreboard as the viewer reads it.
 */
export type ScoreboardView = {
  phase: ContestStage;
  /**
   * Whether the board may still change: the contest runs or a submission
   * is still being judged. The board polls while it does.
   */
  live: boolean;
  scoring_mode: ScoringMode;
  feedback_level: FeedbackLevel;
  scoreboard_visibility: ScoreboardVisibility;
  scoreboard_tiebreaker: ScoreboardTiebreaker;
  /**
   * Each problem's maximum under its current subtasks.
   */
  max_scores: {
    [key in number]: number
  };
  /**
   * The contest's problems in its order, with its labels: the board's
   * columns.
   */
  problems: Array<BoardColumn>;
  /**
   * Whether `rankings` holds every participant, rather than only the
   * viewer's own row (or nothing, for a viewer with none).
   */
  full_board: boolean;
  /**
   * The rows, in board order.
   */
  rankings: Array<RankEntry>;
};

export type ScoreboardVisibility = "admins_only" | "all_contest_viewers";

export type ScoringMode = "max_submission" | "sum_best_subtask" | "best_tokened_or_last";

/**
 * The viewer's last judged submission to a problem; each is null where
 * their feedback level withholds it.
 */
export type SubmissionStatusView = {
  last_submission_verdict: string | null;
  last_submission_score: number | null;
};

export type SubtaskInfo = {
  name: string;
  scoring_method: SubtaskScoringMethod;
  max_score: number;
  /**
   * For a viewer who may see which test cases it holds.
   */
  test_cases?: Array<string>;
  depends_on: Array<string>;
};

/**
 * One subtask's result as judging scored it, in the order of the subtasks
 * the judgement was scored by.
 */
export type SubtaskScoreDetail = {
  name: string;
  scoring_method: SubtaskScoringMethod;
  score: number;
  max_score: number;
  /**
   * Whether a subtask it depends on failed, so it scored 0 whatever its
   * own tests did.
   */
  gated: boolean;
};

/**
 * The subtask results a judgement was scored with.
 */
export type SubtaskScores = {
  /**
   * Null where the viewer reads no subtask's score.
   */
  subtasks: Array<SubtaskScoreDetail> | null;
  /**
   * The maximum the judgement was scored against; null until it stands,
   * or where the viewer reads no total.
   */
  max_score: number | null;
};

/**
 * How a subtask scores from its members' score ratios. Each method owns
 * both its score (`score`) and when one member settles the subtask so its
 * remaining members need no judging (`settled_by`), so the two never
 * disagree.
 */
export type SubtaskScoringMethod = "group_min" | "all_or_nothing" | "sum" | "group_mul";

/**
 * How a problem scores, as far as the viewer's feedback level shows it.
 */
export type TaskInfo = {
  scoring_mode: ScoringMode;
  /**
   * The level this viewer reads results at now: the contest's own while
   * it runs, everything for staff and once it has ended. A token they
   * spent on one submission shows more of that one.
   */
  feedback_level: FeedbackLevel;
  /**
   * The problem's maximum, public at every level, as on the scoreboard.
   */
  max_score: number;
  subtasks?: Array<SubtaskInfo>;
  /**
   * Each test case's id by its label, for a viewer who may see which test
   * cases a subtask holds.
   */
  label_map?: {
    [key in string]: number
  };
  /**
   * Each test case's maximum by its label, for the same viewer.
   */
  test_case_max_scores?: {
    [key in string]: number
  };
};

export type TokenMode = "none" | "fixed_budget" | "regenerating";

export type TokenStatus = {
  mode: TokenMode;
  available: number;
  used: number;
  total: number;
  next_regen_at: string | null;
  tokened_submission_ids: Array<number>;
  /**
   * The viewer's submissions a token can be spent on now, newest first:
   * judged and not yet tokened. A submission's own status cannot say so,
   * since feedback may withhold it from its owner.
   */
  usable_submissions: Array<UsableSubmission>;
};

/**
 * What is left of the contestant's tokens once one is spent.
 */
export type TokensLeft = {
  remaining_tokens: number;
};

/**
 * A submission a token can be spent on now, with its problem.
 */
export type UsableSubmission = {
  submission_id: number;
  problem_id: number;
};

/** What each route answers with, and the body it reads. */
export interface Routes {
  'POST /api/plugins/ioi/contests/{contest_id}/submissions/{submission_id}/token': {
    answer: TokensLeft;
  };
  'GET /api/plugins/ioi/contests/{contest_id}/scoreboard': {
    answer: ScoreboardView & ScoreboardPageBody<ScoreboardView['rankings'][number]>;
  };
  'GET /api/plugins/ioi/contests/{contest_id}/info': {
    answer: ContestInfo;
  };
  'GET /api/plugins/ioi/contests/{contest_id}/problems/{problem_id}/config': {
    answer: TaskInfo;
  };
  'GET /api/plugins/ioi/contests/{contest_id}/problems/{problem_id}/submission-status': {
    answer: SubmissionStatusView;
  };
  'GET /api/plugins/ioi/contests/{contest_id}/token-status': {
    answer: TokenStatus;
  };
  'GET /api/plugins/ioi/contests/{contest_id}/submissions/{submission_id}/subtask-scores': {
    answer: SubtaskScores;
  };
}
