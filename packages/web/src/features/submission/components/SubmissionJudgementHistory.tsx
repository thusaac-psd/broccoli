import {
  errorCodeText,
  parseApiError,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useAsyncSubmit, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange, useLiveQuery } from '@broccoli/web-sdk/live';
import {
  SUBMISSION_REJUDGE,
  SYSTEM_ADMIN,
} from '@broccoli/web-sdk/permissions';
import type { SubmissionJudgement } from '@broccoli/web-sdk/submission';
import {
  getVerdictBadge,
  LIST_POLL_MS,
  submissionViewKeys,
} from '@broccoli/web-sdk/submission';
import {
  Badge,
  Button,
  QueryErrorState,
  ShowMoreList,
  TextPreview,
  Timestamp,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Loader2,
  RotateCcw,
  Trash2,
} from 'lucide-react';
import { useMemo, useState } from 'react';
import { toast } from 'sonner';

import type { ContestTypeScoring } from '@/features/submission/utils/score-display';
import { WorkerPicker } from '@/features/system/components/WorkerPicker';

import { SubmissionTestCases } from './SubmissionTestCases';
import { testCaseDiffStatus } from './testCaseDiff';

const NO_JUDGEMENTS: SubmissionJudgement[] = [];

const PRESERVE_TARGET_WORKER = '__preserve__';

interface Props {
  submissionId: number;
  /**
   * How the submission's contest type scores: a pass-or-fail type's versions
   * show no score or score change, since the verdict says it all.
   */
  scoring: ContestTypeScoring;
}

export function SubmissionJudgementHistory({ submissionId, scoring }: Props) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const [confirm, confirmDialog] = useConfirmDialog();
  const canRejudge = !!user?.permissions.includes(SUBMISSION_REJUDGE);
  // Judgement version history (including versions not applied yet) is a
  // judging-operations view. Contestants must only ever see the current
  // verdict, so the whole panel is gated behind the rejudge permission.
  const canViewHistory = canRejudge;
  const canPinWorker = !!user?.permissions.includes(SYSTEM_ADMIN);
  const [targetWorkerId, setTargetWorkerId] = useState(PRESERVE_TARGET_WORKER);
  const [expandedJudgementIds, setExpandedJudgementIds] = useState<Set<number>>(
    () => new Set(),
  );

  const judgementsQuery = useLiveQuery({
    queryKey: submissionViewKeys.judgements(submissionId),
    enabled: canViewHistory,
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/submissions/{id}/judgements',
        {
          params: { path: { id: submissionId } },
        },
      );
      if (error) throw error;
      return data;
    },
    // A version being judged is read again until its result is in.
    pace: (versions: SubmissionJudgement[] | undefined) =>
      versions?.some((version) => !version.is_finalized) ? LIST_POLL_MS : false,
    live: { pollOnly: 'a version not applied yet says nothing on the stream' },
  });
  const judgementsState = useQueryState(judgementsQuery);
  const isLoading = judgementsState.status === 'loading';
  const judgements = judgementsQuery.data ?? NO_JUDGEMENTS;

  const currentJudgement = useMemo(
    () => judgements.find((judgement) => judgement.is_current) ?? null,
    [judgements],
  );

  const toggleExpanded = (judgementId: number) => {
    setExpandedJudgementIds((previous) => {
      const next = new Set(previous);
      if (next.has(judgementId)) {
        next.delete(judgementId);
      } else {
        next.add(judgementId);
      }
      return next;
    });
  };

  const invalidate = () =>
    announceChange('judgements', { submission: submissionId });

  const rejudge = async (applyImmediately: boolean) => {
    const { error } = await apiClient.POST('/submissions/{id}/rejudge', {
      params: { path: { id: submissionId } },
      body: {
        apply_immediately: applyImmediately,
        ...(canPinWorker && targetWorkerId !== PRESERVE_TARGET_WORKER
          ? { target_worker_id: targetWorkerId }
          : {}),
      },
    });
    if (error) throw error;
    toast.success(t('submissionDetail.rejudgeQueued'));
    await invalidate();
  };
  const rejudging = useAsyncSubmit();

  const apply = async (judgementId: number, force: boolean) => {
    const { error } = await apiClient.POST(
      '/submissions/{id}/judgements/{judgement_id}/apply',
      {
        params: {
          path: { id: submissionId, judgement_id: judgementId },
          query: { force },
        },
      },
    );
    if (error) throw error;
    toast.success(t('submissionDetail.judgementApplied'));
    await invalidate();
  };

  // Applying, discarding and rejudging with the result applied at once each
  // replace or delete a result, so they ask first.
  const confirmApply = ({ id, version }: SubmissionJudgement) =>
    confirm({
      title: t('submissionDetail.applyConfirm', { version }),
      description: t('submissionDetail.applyConfirmHint'),
      confirmLabel: t('submissionDetail.applyVersion'),
      failureMessage: t('submissionDetail.applyError'),
      onConfirm: () =>
        apply(id, false).catch((error: unknown) => {
          // Judged against inputs the problem has changed since: applied only
          // once the user confirms that too, in a dialog that takes this
          // one's place.
          if (parseApiError(error)?.code === 'JUDGED_ON_OTHER_INPUTS') {
            confirm({
              title: t('submissionDetail.applyOtherInputs'),
              description: errorMessage(
                error,
                t('submissionDetail.applyError'),
              ),
              confirmLabel: t('submissionDetail.applyVersion'),
              failureMessage: t('submissionDetail.applyError'),
              onConfirm: () => apply(id, true),
            });
          }
          throw error;
        }),
    });

  const confirmDiscard = ({ id, version }: SubmissionJudgement) =>
    confirm({
      title: t('submissionDetail.discardConfirm', { version }),
      description: t('submissionDetail.discardConfirmHint'),
      confirmLabel: t('submissionDetail.discardVersion'),
      destructive: true,
      failureMessage: t('submissionDetail.discardError'),
      onConfirm: async () => {
        const { error } = await apiClient.POST(
          '/submissions/{id}/judgements/{judgement_id}/discard',
          { params: { path: { id: submissionId, judgement_id: id } } },
        );
        if (error) throw error;
        toast.success(t('submissionDetail.judgementDiscarded'));
        await invalidate();
      },
    });

  const confirmRejudgeNow = () =>
    confirm({
      title: t('submissions.bulkRejudge.confirmTitle', { count: 1 }),
      description: t('submissions.bulkRejudge.confirmImmediately'),
      confirmLabel: t('submissionDetail.rejudgeNow'),
      failureMessage: t('submissionDetail.rejudgeError'),
      onConfirm: () => rejudge(true),
    });

  if (!canViewHistory) return null;

  return (
    <div className="rounded-lg border bg-card px-6 py-5">
      {confirmDialog}
      <div className="flex flex-wrap items-center gap-3">
        <h2 className="text-sm font-semibold">
          {t('submissionDetail.versions')}
        </h2>
        {isLoading && (
          <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" />
        )}
        {canRejudge && (
          <>
            {canPinWorker && (
              <WorkerPicker
                choices={[
                  {
                    value: PRESERVE_TARGET_WORKER,
                    label: t('submissionDetail.workerPreserveRouting'),
                  },
                  { value: '', label: t('submissionDetail.workerSharedPool') },
                ]}
                onPick={setTargetWorkerId}
                trigger={
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    aria-label={t('submissionDetail.workerTarget')}
                    className="ml-auto max-w-56 justify-between gap-1 font-normal"
                  >
                    <span className="truncate">
                      {targetWorkerId === PRESERVE_TARGET_WORKER
                        ? t('submissionDetail.workerPreserveRouting')
                        : targetWorkerId === ''
                          ? t('submissionDetail.workerSharedPool')
                          : targetWorkerId}
                    </span>
                    <ChevronDown className="h-3.5 w-3.5 shrink-0" />
                  </Button>
                }
              />
            )}
            <Button
              size="sm"
              variant="outline"
              disabled={rejudging.submitting}
              onClick={() =>
                void rejudging.submit(
                  () => rejudge(false),
                  t('submissionDetail.rejudgeError'),
                )
              }
            >
              {rejudging.submitting ? (
                <Loader2 className="mr-1 h-4 w-4 animate-spin" />
              ) : (
                <RotateCcw className="mr-1 h-4 w-4" />
              )}
              {t('submissionDetail.rejudgeLater')}
            </Button>
            <Button
              size="sm"
              disabled={rejudging.submitting}
              onClick={confirmRejudgeNow}
            >
              <RotateCcw className="mr-1 h-4 w-4" />
              {t('submissionDetail.rejudgeNow')}
            </Button>
          </>
        )}
      </div>

      {judgementsState.status === 'error' && (
        <QueryErrorState
          className="py-6"
          state={judgementsState}
          failure={t('submissionDetail.versionsLoadFailed')}
        />
      )}
      <ShowMoreList items={judgements} limit={5} step={10}>
        {(shown) => (
          <div className="mt-4 divide-y">
            {shown.map((judgement) => (
              <JudgementRow
                key={judgement.id}
                judgement={judgement}
                currentJudgement={currentJudgement}
                showScores={scoring !== 'pass_fail'}
                expanded={expandedJudgementIds.has(judgement.id)}
                canManage={canRejudge}
                onToggleExpanded={() => toggleExpanded(judgement.id)}
                onApply={() => confirmApply(judgement)}
                onDiscard={() => confirmDiscard(judgement)}
              />
            ))}
          </div>
        )}
      </ShowMoreList>
    </div>
  );
}

function JudgementRow({
  judgement,
  currentJudgement,
  showScores,
  expanded,
  canManage,
  onToggleExpanded,
  onApply,
  onDiscard,
}: {
  judgement: SubmissionJudgement;
  currentJudgement: SubmissionJudgement | null;
  showScores: boolean;
  expanded: boolean;
  canManage: boolean;
  onToggleExpanded: () => void;
  onApply: () => void;
  onDiscard: () => void;
}) {
  const { t, lookup } = useTranslation();
  const { label, variant } = getVerdictBadge(judgement, { t, lookup });

  // The code's translation, when the packs have one.
  const errorText = judgement.error_code
    ? errorCodeText(judgement.error_code, { lookup })
    : undefined;

  const detailsVisible =
    judgement.compile_output ||
    judgement.error_code ||
    judgement.error_message ||
    (judgement.test_case_pagination?.total ??
      judgement.test_case_results.length) > 0;
  const caseChanges = {
    changed: judgement.case_changes ?? 0,
    unknown:
      judgement.case_changes == null && judgement.id !== currentJudgement?.id
        ? (judgement.test_case_pagination?.total ?? 0)
        : 0,
  };

  return (
    <div className="py-3 text-sm">
      <div className="flex flex-wrap items-center gap-3">
        <Button
          type="button"
          size="icon"
          variant="ghost"
          className="h-7 w-7"
          onClick={onToggleExpanded}
          aria-expanded={expanded}
          aria-label={t(
            expanded
              ? 'submissionDetail.collapseVersion'
              : 'submissionDetail.expandVersion',
            { version: String(judgement.version) },
          )}
        >
          {expanded ? (
            <ChevronDown className="h-4 w-4" />
          ) : (
            <ChevronRight className="h-4 w-4" />
          )}
        </Button>
        <div className="w-14 font-mono font-semibold tabular-nums">
          {t('common.version', { version: judgement.version })}
        </div>
        <Badge variant={variant}>{label}</Badge>
        {judgement.is_current && (
          <Badge variant="outline">
            {t('submissionDetail.currentVersion')}
          </Badge>
        )}
        {!judgement.is_finalized && (
          <Badge variant="secondary">
            {t('submissionDetail.pendingVersion')}
          </Badge>
        )}
        {judgement.config_issues && (
          <Badge
            variant="outline"
            className="gap-1 border-amber-500/60 text-amber-700 dark:text-amber-300"
            title={t('submissionDetail.configIssues.judged')}
          >
            <AlertTriangle className="h-3 w-3" />
            {t('submissionDetail.configIssues.badge')}
          </Badge>
        )}
        {judgement.judged_on_earlier_inputs && (
          <Badge
            variant="outline"
            className="gap-1 border-amber-500/60 text-amber-700 dark:text-amber-300"
            title={t('submissionDetail.earlierInputs.judged')}
          >
            <AlertTriangle className="h-3 w-3" />
            {t('submissionDetail.earlierInputs.badge')}
          </Badge>
        )}
        {judgement.target_worker_id && (
          <Badge variant="outline" className="font-mono">
            {judgement.target_worker_id}
          </Badge>
        )}
        <span className="text-xs text-muted-foreground">
          <Timestamp value={judgement.created_at} format="relative" />
        </span>
        {showScores && judgement.score != null && (
          <span className="ml-auto font-mono tabular-nums">
            {formatNumber(judgement.score)} {t('result.pointsUnit')}
          </span>
        )}
        {canManage &&
          !judgement.is_current &&
          judgement.is_finalized &&
          // A superseded judgement never got a result to apply.
          judgement.status !== 'Superseded' && (
            <Button size="sm" variant="outline" onClick={onApply}>
              <Check className="mr-1 h-4 w-4" />
              {t('submissionDetail.applyVersion')}
            </Button>
          )}
        {canManage && !judgement.is_current && judgement.is_finalized && (
          <Button size="sm" variant="ghost" onClick={onDiscard}>
            <Trash2 className="mr-1 h-4 w-4" />
            {t('submissionDetail.discardVersion')}
          </Button>
        )}
      </div>

      {expanded && (
        <div className="ml-10 mt-3 space-y-4 border-l pl-4">
          <JudgementDeltaSummary
            judgement={judgement}
            currentJudgement={currentJudgement}
            showScores={showScores}
            caseChanges={caseChanges}
          />

          {(judgement.compile_output ||
            judgement.error_code ||
            judgement.error_message) && (
            <div className="space-y-2">
              {judgement.error_code && (
                <div className="text-xs text-muted-foreground">
                  {t('submissionDetail.errorCode')}: {judgement.error_code}
                  {errorText && <> ({errorText})</>}
                </div>
              )}
              {judgement.error_message && (
                <TextPreview
                  label={t('result.systemMessage')}
                  text={judgement.error_message}
                />
              )}
              {judgement.compile_output && (
                <div>
                  <div className="mb-1 text-xs font-medium text-muted-foreground">
                    {t('result.compileOutput')}
                  </div>
                  <TextPreview
                    label={t('result.compileOutput')}
                    text={judgement.compile_output}
                  />
                </div>
              )}
            </div>
          )}

          {(judgement.test_case_pagination?.total ??
            judgement.test_case_results.length) > 0 && (
            <div className="space-y-2">
              <div className="text-xs font-medium text-muted-foreground">
                {t('submissionDetail.resultDetails')}
              </div>
              <SubmissionTestCases
                submissionId={judgement.submission_id}
                judgementId={judgement.id}
                live={!judgement.is_finalized}
                status={judgement.status}
                comparisonJudgementId={currentJudgement?.id}
                renderDiff={(testCase, currentTestCase) => (
                  <TestCaseDiffNote
                    testCase={testCase}
                    currentTestCase={currentTestCase}
                    showScores={showScores}
                  />
                )}
              />
            </div>
          )}

          {!detailsVisible && (
            <div className="rounded-md border border-dashed p-3 text-xs text-muted-foreground">
              {t('submissionDetail.noVisibleResultDetails')}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function JudgementDeltaSummary({
  judgement,
  currentJudgement,
  showScores,
  caseChanges,
}: {
  judgement: SubmissionJudgement;
  currentJudgement: SubmissionJudgement | null;
  showScores: boolean;
  caseChanges: CaseChangeCounts;
}) {
  const { t } = useTranslation();
  if (!currentJudgement || judgement.id === currentJudgement.id) return null;

  const scoreDelta = showScores
    ? formatDelta(judgement.score, currentJudgement.score)
    : null;
  const timeDelta = formatDelta(
    judgement.time_used,
    currentJudgement.time_used,
  );
  const memoryDelta = formatDelta(
    judgement.memory_used,
    currentJudgement.memory_used,
  );

  if (
    !scoreDelta &&
    !timeDelta &&
    !memoryDelta &&
    caseChanges.changed === 0 &&
    caseChanges.unknown === 0
  ) {
    return null;
  }

  return (
    <div className="flex flex-wrap gap-2 text-xs text-muted-foreground">
      {scoreDelta && (
        <Badge variant="outline">
          {t('submissionDetail.scoreDelta', { value: scoreDelta })}
        </Badge>
      )}
      {timeDelta && (
        <Badge variant="outline">
          {t('submissionDetail.timeDelta', { value: timeDelta })}
        </Badge>
      )}
      {memoryDelta && (
        <Badge variant="outline">
          {t('submissionDetail.memoryDelta', { value: memoryDelta })}
        </Badge>
      )}
      {caseChanges.changed > 0 && (
        <Badge variant="outline">
          {t('submissionDetail.caseChanges', {
            count: String(caseChanges.changed),
          })}
        </Badge>
      )}
      {caseChanges.unknown > 0 && (
        <Badge variant="outline">
          {t('submissionDetail.caseChangesUnknown', {
            count: String(caseChanges.unknown),
          })}
        </Badge>
      )}
    </div>
  );
}

function TestCaseDiffNote({
  currentTestCase,
  testCase,
  showScores,
}: {
  currentTestCase: SubmissionJudgement['test_case_results'][number] | undefined;
  testCase: SubmissionJudgement['test_case_results'][number];
  showScores: boolean;
}) {
  const { t, lookup } = useTranslation();
  if (!currentTestCase) {
    return (
      <Badge variant="outline">{t('submissionDetail.newCaseInVersion')}</Badge>
    );
  }

  const status = testCaseDiffStatus(testCase, currentTestCase);
  if (status === 'unchanged') return null;

  if (status === 'unknown') {
    // Both this version's and the current version's fields are masked by a
    // visibility rule (a scoreboard freeze, a feedback level) for this
    // viewer: we genuinely cannot tell whether the result changed. That is
    // a different fact from "it did not change" and must say so rather
    // than staying silent.
    return (
      <Badge variant="outline">{t('submissionDetail.maskedCaseDiff')}</Badge>
    );
  }

  // `status === 'changed'`: at least one field is observably different.
  // The current verdict/score themselves may still individually be masked
  // (a different field could be the one that changed), so fall back to an
  // explicit placeholder instead of feeding `null`/`undefined` into the
  // translation interpolation.
  const verdictLabel = currentTestCase.verdict
    ? getVerdictBadge(
        { verdict: currentTestCase.verdict, status: 'Judged' },
        { t, lookup },
      ).label
    : t('submissionDetail.hiddenValue');
  if (!showScores) {
    return (
      <Badge variant="outline">
        {t('submissionDetail.changedFromCaseVerdict', {
          verdict: verdictLabel,
        })}
      </Badge>
    );
  }
  const scoreLabel =
    currentTestCase.score == null
      ? t('submissionDetail.hiddenValue')
      : formatNumber(currentTestCase.score);

  return (
    <Badge variant="outline">
      {t('submissionDetail.changedFromCase', {
        verdict: verdictLabel,
        score: scoreLabel,
      })}
    </Badge>
  );
}

interface CaseChangeCounts {
  changed: number;
  unknown: number;
}

function formatDelta(
  value: number | null | undefined,
  current: number | null | undefined,
) {
  if (value == null || current == null) return null;

  const delta = value - current;
  if (delta === 0) return null;

  return `${delta > 0 ? '+' : ''}${formatNumber(delta)}`;
}

function formatNumber(value: number) {
  return Number.isInteger(value) ? String(value) : value.toFixed(2);
}
