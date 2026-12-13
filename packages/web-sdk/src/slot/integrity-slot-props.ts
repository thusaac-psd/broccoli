/**
 * What a contest's activity timeline lets the components beside it do, so a
 * plugin's findings about a submission (a similar program, a match) connect
 * to the rows of the timeline instead of standing apart from it.
 */
export interface IntegrityTimelineLinks {
  /** The contestants whose activity the timeline shows, in their order. */
  userIds: readonly number[];
  /**
   * Scrolls the timeline to a submission and marks it. `at` is when it was
   * submitted (ISO 8601), so a submission on another page is found too.
   */
  showSubmission: (submissionId: number, at: string) => void;
  /**
   * Marks the rows of these submissions while something about them is
   * pointed at or focused; `null` clears the marks.
   */
  highlightSubmissions: (submissionIds: readonly number[] | null) => void;
  /** Shows this contestant's activity merged with the timeline's first. */
  compareWith: (userId: number) => void;
}

/** The props of a component in the `contest.integrity.submission` slot. */
export interface IntegritySubmissionSlotProps {
  contestId: number;
  submissionId: number;
  /** Who submitted it. */
  userId: number;
  /**
   * Every submission on the timeline's page, in a stable order, so one
   * request can answer for the whole page.
   */
  pageSubmissionIds: readonly number[];
  timeline: IntegrityTimelineLinks;
}

/** The props of a component in the `contest.integrity.contestant` slot. */
export interface IntegrityContestantSlotProps {
  contestId: number;
  userId: number;
  /** The contestant merged into the timeline, if any. */
  withUserId: number | null;
  timeline: IntegrityTimelineLinks;
}
