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
export interface ContestTypeScoring {
  contest_type: string;
  pass_fail: boolean;
}

/**
 * Whether `contestType` scores its submissions: every type does but one its
 * plugin registered as pass or fail, and one no plugin registers (yet) is
 * read as scoring.
 */
export function contestTypeScores(
  handlers: readonly ContestTypeScoring[] | undefined,
  contestType: string,
): boolean {
  return !handlers?.some(
    (handler) => handler.contest_type === contestType && handler.pass_fail,
  );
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
 * contest's plugin or its outcome is withheld. A submission of a type that
 * does not score (`scored` false, {@link contestTypeScores}) shows none: its
 * verdict says it all.
 */
export function getSubmissionScoreDisplay(
  outcome: SubmissionOutcome,
  score: number | null | undefined,
  t: Translate,
  scored = true,
): SubmissionScoreDisplay {
  if (!scored) return { kind: 'none' };
  if (outcome.status === 'Judged' && score != null) {
    return { kind: 'score', value: formatScoreValue(score) };
  }
  if (submissionPhase(outcome) === 'judging') {
    return { kind: 'placeholder', label: t('result.scoreInProgress') };
  }
  return { kind: 'placeholder', label: t('result.scoreUnavailable') };
}
