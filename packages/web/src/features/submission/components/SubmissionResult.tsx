import {
  errorCodeText,
  errorKind,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  parseSubmissionError,
  progressLabel,
  type Submission,
  submissionPhase,
  withheldLabel,
} from '@broccoli/web-sdk/submission';
import { TextPreview } from '@broccoli/web-sdk/ui';
import { Timer, XCircle } from 'lucide-react';

import { ReadOnlyCodeViewer } from './ReadOnlyCodeViewer';
import { SubmissionTestCases } from './SubmissionTestCases';

interface SubmissionResultProps {
  submission?: Submission | null;
  isSubmitting?: boolean;
}

export function SubmissionResult({
  submission,
  isSubmitting,
}: SubmissionResultProps) {
  const { t, lookup } = useTranslation();

  // No submission yet - prompt
  if (!submission && !isSubmitting) {
    return (
      <div className="flex items-center justify-center h-32 text-muted-foreground">
        {t('result.submitPrompt')}
      </div>
    );
  }

  // One activity spinner, while the submission is being judged and has no
  // live test cases to show yet. A submission waiting for its contest's
  // plugin shows no activity: its badge says why (see `submissionPhase`).
  const status = submission?.status;
  const phase = submission ? submissionPhase(submission) : 'judging';
  if (
    (!submission && isSubmitting) ||
    (phase === 'judging' && status !== 'Running')
  ) {
    const statusLabel = progressLabel(status, t);

    return (
      <div className="flex items-center justify-center h-32">
        <div className="flex flex-col items-center gap-2">
          <div className="animate-spin rounded-full h-8 w-8 border-b-2 border-primary" />
          <p className="text-sm text-muted-foreground">{statusLabel}</p>
        </div>
      </div>
    );
  }

  if (!submission) return null;

  const result = submission.result;
  const isRunning = status === 'Running';
  const testCases = result?.test_case_results ?? [];
  const isSystemError =
    status === 'SystemError' || result?.verdict === 'SystemError';
  // A result whose test case rows and their count are both withheld (a
  // contest that hides per-test results while it runs) says so once.
  const testsWithheld =
    !!result &&
    result.test_case_pagination == null &&
    testCases.length === 0 &&
    (status === 'Running' || status === 'Judged') &&
    !isSystemError;
  // A submission that never compiled ran no test case: its compiler output
  // is the whole result.
  const isCompilationError = status === 'CompilationError';

  return (
    <div className="space-y-2">
      {/* Code viewer (collapsed by default) */}
      {submission.files && submission.files.length > 0 && (
        <ReadOnlyCodeViewer
          files={submission.files}
          language={submission.language}
        />
      )}

      {/* A withheld outcome says why, in place of a result */}
      {submission.withheld && (
        <div
          role="status"
          className="py-6 text-center text-sm text-muted-foreground"
        >
          {withheldLabel(submission.withheld, { t, lookup })}
        </div>
      )}

      {/* Compilation error output, under its preview's own label */}
      {isCompilationError && result?.compile_output && (
        <div className="mb-4">
          <TextPreview
            label={t('result.compileOutput')}
            text={result.compile_output}
          />
        </div>
      )}

      {/* System error: for whoever sees diagnostics, its cause in the UI
          language (by its code) with the server's own words as detail; for
          everyone else a generic explanation with the judgement id to quote
          to staff. */}
      {isSystemError && (result?.error_code || result?.error_message) && (
        <div className="mb-4 space-y-2 text-sm">
          <div className="font-medium text-destructive">
            {t('result.systemMessage')}
          </div>
          <p className="text-destructive">
            {(result.error_code &&
              errorCodeText(result.error_code, { lookup })) ||
              t('result.systemErrorGeneric', {
                reference: result.judgement_id ?? submission.id,
              })}
          </p>
          {result.error_message && (
            <TextPreview
              label={t('result.systemDetail')}
              text={result.error_message}
            />
          )}
        </div>
      )}
      {isSystemError && !result?.error_code && !result?.error_message && (
        <div className="mb-4 text-sm text-destructive">
          {t('result.systemErrorGeneric', {
            reference: result?.judgement_id ?? submission.id,
          })}
        </div>
      )}

      {/* Test case results */}
      <Slot
        name="submission-result.content"
        as="div"
        className="space-y-2"
        slotProps={{ submission, testCases }}
      >
        {isCompilationError ? null : testsWithheld ? (
          <p className="py-3 text-sm text-muted-foreground">
            {t('result.testDetailsHidden')}
          </p>
        ) : (result?.test_case_pagination?.total ?? testCases.length) > 0 ? (
          <SubmissionTestCases
            key={`${submission.id}:${result?.judgement_id}`}
            submissionId={submission.id}
            judgementId={result?.judgement_id}
            live={isRunning}
            status={submission.status}
          />
        ) : (
          !isRunning &&
          status === 'Judged' && (
            <div className="text-center text-muted-foreground py-8">
              {t('result.noResults')}
            </div>
          )
        )}
      </Slot>
    </div>
  );
}

/**
 * Why the server refused a submit or run, in the user's language. Plugins
 * that refuse submissions (a cooldown, a submission limit) render their own
 * explanation through the `submission-result.rejection` slot, from the
 * error's `code` and `details`.
 */
export function SubmissionRejection({
  error,
  failure,
}: {
  error: unknown;
  failure: string;
}) {
  return (
    <Slot
      name="submission-result.rejection"
      slotProps={{ error: parseSubmissionError(error) }}
    >
      <RejectionMessage error={error} failure={failure} />
    </Slot>
  );
}

function RejectionMessage({
  error,
  failure,
}: {
  error: unknown;
  failure: string;
}) {
  const errorMessage = useErrorMessage();
  const message = errorMessage(error, failure);
  if (errorKind(error) === 'rateLimited') {
    return (
      <div
        role="alert"
        className="flex items-center gap-2 text-amber-600 dark:text-amber-400 text-sm py-2"
      >
        <Timer className="h-4 w-4 shrink-0" />
        <span>{message}</span>
      </div>
    );
  }
  return (
    <div
      role="alert"
      className="flex items-center gap-2 text-destructive text-sm py-2"
    >
      <XCircle className="h-4 w-4 shrink-0" />
      <span>{message}</span>
    </div>
  );
}
