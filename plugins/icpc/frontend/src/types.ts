import type { ScoreboardPageBody } from '@broccoli/web-sdk/contest';
import type { Verdict } from '@broccoli/web-sdk/submission';
import type { UserDisplayIdentity } from '@broccoli/web-sdk/utils';

export interface IcpcContestInfoResponse {
  penalty_minutes: number;
  count_compile_error: boolean;
  show_test_details: boolean;
  /** Minutes before the end the board freezes; 0 for no freeze. */
  freeze_minutes: number;
}

export interface ProblemCell {
  attempts: number;
  solved: boolean;
  time?: number;
  penalty?: number;
  first_solve?: boolean;
  /** Submissions made during the freeze on a not-yet-solved problem (verdict hidden). */
  pending?: number;
}

export interface ProblemStat {
  solved: number;
  attempted: number;
}

export interface StandingsEntry extends UserDisplayIdentity {
  /** `null` when the board shows only the viewer's own row. */
  rank: number | null;
  user_id: number;
  /** The people the team's account stands for, in roster order; absent when none are listed. */
  members?: string[];
  solved: number;
  penalty: number;
  problems: Record<string, ProblemCell>;
  /**
   * Organizers disqualified the team: it is shown, unranked (`rank` is
   * `null`), after every ranked team, and counted in no problem's totals.
   */
  disqualified?: boolean;
  /** Why it was disqualified; sent to organizers only. */
  disqualified_reason?: string;
}

/** A page of the standings: the server pages the board (see `ScoreboardPageBody`). */
export interface StandingsResponse extends ScoreboardPageBody<StandingsEntry> {
  phase: 'before' | 'during' | 'after';
  /** Whether the board may still change: the contest runs, a submission is still being judged, or a frozen board awaits its reveal. */
  live: boolean;
  /** True when the contestant view is currently frozen (final N minutes). */
  frozen?: boolean;
  /** True once an organizer has manually revealed the final board. */
  revealed?: boolean;
  /** True for organizers while a freeze is in effect / pending reveal. */
  can_reveal?: boolean;
  /**
   * On an organizer's live board while contestants read a frozen one: when
   * their board froze (epoch milliseconds). `null` otherwise.
   */
  contestants_frozen_since_ms?: number | null;
  penalty_minutes: number;
  problem_labels: string[];
  /** False when `rows` holds only the viewer's own row, or nothing. */
  full_board: boolean;
  /**
   * Per problem label, the teams that solved it and the teams that tried it,
   * over the whole board as this viewer sees it (a frozen board counts its
   * frozen tries as tries, not solves). Absent on a board of the viewer's
   * own row only, and from a server that predates it.
   */
  problem_stats?: Record<string, ProblemStat> | null;
  /**
   * Whether this viewer may open a cell's list of tries: organizers, and
   * viewers who are not contestants while the contest publishes its results.
   */
  tries_shown?: boolean;
  /** The page's rows, in board order. */
  rows: StandingsEntry[];
}

/** What one try in a cell's list shows. */
export type AttemptResult = 'accepted' | 'rejected' | 'pending';

/** One try a team made on a problem, oldest first. */
export interface Attempt {
  /** The contest minute it was made in, on the team's own clock. */
  minute: number;
  result: AttemptResult;
  /** The judged verdict; absent while pending. */
  verdict?: Verdict;
  /** Whether it counts toward the cell (a penalty try, or the solve). */
  counts: boolean;
  /** Sent to organizers only, who may open the submission. */
  submission_id?: number;
}

/** Every try one team made on one problem, as this viewer's board shows them. */
export interface AttemptsResponse {
  user_id: number;
  username: string;
  display_name: string;
  members: string[];
  label: string;
  /** Whether the viewer's board is frozen, so tries since the freeze are pending. */
  frozen: boolean;
  penalty_minutes: number;
  attempts: Attempt[];
}
