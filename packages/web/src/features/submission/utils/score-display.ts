import type { I18nContextValue } from '@broccoli/web-sdk/i18n';
import {
  type SubmissionOutcome,
  submissionPhase,
} from '@broccoli/web-sdk/submission';

type Translate = I18nContextValue['t'];

export type SubmissionScoreDisplay =
  | { kind: 'score'; value: string }
  | { kind: 'placeholder'; label: string }
  | { kind: 'none' };

/** What a registered contest type says about its scores. */
export interface ContestTypeHandlerScoring {
  contest_type: string;
  pass_fail: boolean;
}

/**
 * How a contest type's submissions are scored: `scores` for a type that
 * scores them, `pass_fail` for one its plugin registered as pass or fail,
 * and `unknown` until the registries load or while no plugin registers the
 * type (its plugin is unloaded or failing), when a score may be one that
 * says nothing.
 */
export type ContestTypeScoring = 'scores' | 'pass_fail' | 'unknown';

/** The {@link ContestTypeScoring} of `contestType` in `handlers`. */
export function contestTypeScoring(
  handlers: readonly ContestTypeHandlerScoring[] | undefined,
  contestType: string | null,
): ContestTypeScoring {
  const handler = handlers?.find((h) => h.contest_type === contestType);
  if (!handler) return 'unknown';
  return handler.pass_fail ? 'pass_fail' : 'scores';
}

export function formatScoreValue(value: number): string {
  if (!Number.isFinite(value)) return String(value);
  const rounded = Math.round(value * 100) / 100;
  if (Number.isInteger(rounded)) return String(rounded);
  return rounded
    .toFixed(2)
    .replace(/\.0+$/, '')
    .replace(/(\.\d*[1-9])0+$/, '$1');
}

/**
 * A submission's score, or what stands in for it: "in progress" only while
 * it is being judged ({@link submissionPhase}), never while it waits for its
 * contest's plugin or its outcome is withheld. A score shows only for a type
 * known to score ({@link contestTypeScoring}): a pass-or-fail type shows
 * none once judged, its verdict says it all, and one not known yet shows
 * none rather than a score that may say nothing.
 */
export function getSubmissionScoreDisplay(
  outcome: SubmissionOutcome,
  score: number | null | undefined,
  t: Translate,
  scoring: ContestTypeScoring = 'scores',
): SubmissionScoreDisplay {
  if (submissionPhase(outcome) === 'judging') {
    return { kind: 'placeholder', label: t('result.scoreInProgress') };
  }
  if (scoring === 'pass_fail') return { kind: 'none' };
  if (outcome.status === 'Judged' && score != null) {
    return scoring === 'scores'
      ? { kind: 'score', value: formatScoreValue(score) }
      : { kind: 'none' };
  }
  return { kind: 'placeholder', label: t('result.scoreUnavailable') };
}
