import type { components } from '@/api/schema';

export type SubmissionStatus = components['schemas']['SubmissionStatus'];

export type Submission = components['schemas']['SubmissionResponse'];
/**
 * The shape `POST /admin/submissions/fan-out`, `PATCH .../rejudge`, and
 * judgement-apply endpoints return: every field but `id` is optional. `id`
 * is always present; the rest are present (Allow), present-but-`null`
 * (Redact), or entirely absent from the response object (Deny - the caller's
 * own Read visibility into this submission was denied even though the
 * mutation that produced it went through). See
 * `SubmissionResponseAfterMutation`'s doc comment in
 * `packages/server/src/models/submission.rs` for the full contract.
 */
export type SubmissionAfterMutation =
  components['schemas']['SubmissionResponseAfterMutation'];
export type SubmissionSummary = components['schemas']['SubmissionListItem'];
/** Page metadata of a submission list; `total` is null when withheld. */
export type SubmissionListPagination = components['schemas']['ListPagination'];
export type SubmissionJudgement =
  components['schemas']['SubmissionJudgementResponse'];

export type JudgeResult = components['schemas']['JudgeResultResponse'];
export type TestCaseResult = components['schemas']['TestCaseResultResponse'];
export type Verdict = TestCaseResult['verdict'];

/** Where the viewer stands on a contest's problem. */
export type ProblemProgress = components['schemas']['ProblemProgress'];

export type CodeRun = components['schemas']['CodeRunResponse'];
export type CodeRunJudgeResult = components['schemas']['CodeRunJudgeResult'];
export type CodeRunResult = components['schemas']['CodeRunResultResponse'];

export type SubmissionStatusFilterValue = 'all' | SubmissionStatus;

/**
 * Why a submission's outcome (status, verdict, score, result) is left out of
 * a response: the contest's plugin hides it (a freeze, results released
 * later), or cannot decide it.
 */
export type Withheld = components['schemas']['Withheld'];

/** Why a plugin cannot serve what it provides right now. */
export type PluginOutage = components['schemas']['PluginOutage'];

/**
 * The plugin that keeps new work of a resource (a submission, a code run)
 * from running, and what it provides for the work (`provides`): the server's
 * one rule for it, which also parks a submission.
 */
export type ClosedBy = components['schemas']['ClosedBy'];

/** A language whose work is refused while its plugin is disabled. */
export type ClosedLanguage = components['schemas']['ClosedLanguage'];

/** What a unit of work needs a plugin to provide (`ClosedBy.provides`). */
export type Provided = components['schemas']['Provided'];

/**
 * A status as the server shows it to this viewer: `null` (or absent) while
 * the outcome is withheld (see `Withheld`).
 */
export type ShownStatus = SubmissionStatus | null | undefined;

/**
 * Error envelope returned by the server for failed submissions and code
 * runs. The `{ code, message, details? }` shape is an API contract shared
 * by all submission endpoints.
 */
export interface SubmissionError {
  code: string;
  message: string;
  details?: Record<string, unknown>;
}
