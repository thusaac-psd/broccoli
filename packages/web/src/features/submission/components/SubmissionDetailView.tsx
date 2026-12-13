import { useLanguageName, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { getVerdictBadge, submissionPhase } from '@broccoli/web-sdk/submission';
import {
  Badge,
  QueryErrorState,
  RefreshFailedNotice,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { formatKibibytes } from '@broccoli/web-sdk/utils';
import { ArrowLeft, Loader2 } from 'lucide-react';
import { Link, useNavigate } from 'react-router';

import { useCanReviewActivity } from '@/features/integrity/hooks';
import { useContestTypeScoring } from '@/features/submission/hooks/use-contest-type-scoring';
import { useJudgementConfigIssues } from '@/features/submission/hooks/use-judgement-config-issues';
import { useSubmissionDetail } from '@/features/submission/hooks/use-submission-detail';
import {
  usePreviousLocationKey,
  useSubmissionReturn,
} from '@/features/submission/hooks/use-submission-navigation';
import {
  submissionReturnState,
  type SubmissionReturnTarget,
} from '@/features/submission/utils/navigation';
import { getSubmissionScoreDisplay } from '@/features/submission/utils/score-display';

import { CompareWithButton } from './CompareWithButton';
import { JudgementConfigIssuesNotice } from './JudgementConfigIssuesNotice';
import { SubmissionJudgementHistory } from './SubmissionJudgementHistory';
import { SubmissionResult } from './SubmissionResult';

interface SubmissionDetailViewProps {
  submissionId: number;
  /** If provided, links point to contest-scoped routes. Otherwise standalone. */
  contestId?: number;
}

export function SubmissionDetailView({
  submissionId,
  contestId,
}: SubmissionDetailViewProps) {
  const { t, lookup } = useTranslation();
  const languageName = useLanguageName();
  const canReviewActivity = useCanReviewActivity();
  const scoringOf = useContestTypeScoring();
  const detail = useQueryState(useSubmissionDetail(submissionId));
  const submission = detail.status === 'data' ? detail.data : null;

  const returnTarget = useSubmissionReturn(
    submission,
    detail.status === 'loading',
    contestId,
  );
  const judgedWithConfigIssues = useJudgementConfigIssues(
    submissionId,
    submission?.result?.judgement_id,
  );

  if (detail.status === 'loading' || detail.status === 'idle') {
    return (
      <div className="space-y-4">
        <BackLink target={returnTarget} />
        <div className="flex items-center justify-center py-20">
          <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
        </div>
      </div>
    );
  }

  if (detail.status === 'error' || !submission) {
    return (
      <div className="space-y-4">
        <BackLink target={returnTarget} />
        {detail.status === 'error' && (
          <QueryErrorState
            className="py-20"
            state={detail}
            notFound={t('submissionDetail.notFound')}
            failure={t('submissionDetail.loadFailed')}
          />
        )}
      </div>
    );
  }

  const status = submission.status;
  const result = submission.result;

  const { label: verdictLabel, variant: verdictVariant } = getVerdictBadge(
    {
      verdict: result?.verdict,
      status,
      withheld: submission.withheld,
      parked_by: submission.parked_by,
    },
    { t, lookup },
  );
  const phase = submissionPhase(submission);
  const scoreDisplay = getSubmissionScoreDisplay(
    submission,
    result?.score,
    t,
    scoringOf(submission.contest_type),
  );

  const problemLink = contestId
    ? `/contests/${contestId}/problems/${submission.problem_id}`
    : `/problems/${submission.problem_id}`;

  return (
    <div className="min-w-0 space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <BackLink target={returnTarget} />
        <CompareWithButton submission={submission} contestId={contestId} />
      </div>
      {detail.refreshError != null && (
        <RefreshFailedNotice retry={detail.retry} />
      )}

      {/* Header card */}
      <div className="rounded-lg border bg-card">
        <div className="px-4 py-3">
          <div className="flex flex-wrap items-center gap-3">
            <h1 className="text-xl font-bold tabular-nums">#{submission.id}</h1>
            <Badge variant={verdictVariant} className="text-sm">
              {phase === 'judging' && (
                <Loader2 className="mr-1 h-3 w-3 animate-spin" />
              )}
              {verdictLabel}
            </Badge>
            {scoreDisplay.kind === 'score' && (
              <span className="ml-auto font-mono text-lg font-bold tabular-nums text-foreground">
                {scoreDisplay.value}{' '}
                <span className="text-sm font-normal text-muted-foreground">
                  {t('result.pointsUnit')}
                </span>
              </span>
            )}
            {scoreDisplay.kind === 'placeholder' && (
              <span className="ml-auto text-sm font-semibold text-muted-foreground">
                {scoreDisplay.label}
              </span>
            )}
          </div>

          <div className="mt-3 grid grid-cols-2 sm:grid-cols-3 md:grid-cols-5 gap-y-2 gap-x-6 text-sm">
            <MetaItem label={t('submissionDetail.problem')}>
              <Link
                to={problemLink}
                className="font-medium text-foreground hover:text-primary hover:underline transition-colors"
              >
                {submission.problem_title}
              </Link>
            </MetaItem>
            <MetaItem label={t('submissionDetail.user')}>
              {contestId !== undefined && canReviewActivity ? (
                <Link
                  to={`/contests/${contestId}/integrity/${submission.user_id}`}
                  title={t('integrity.openActivity')}
                  className="font-medium text-foreground hover:text-primary hover:underline transition-colors"
                >
                  {submission.username}
                </Link>
              ) : (
                <span className="font-medium text-foreground">
                  {submission.username}
                </span>
              )}
            </MetaItem>
            <MetaItem label={t('submissionDetail.language')}>
              <Badge variant="outline" className="max-w-full font-mono">
                {languageName(submission.language)}
              </Badge>
            </MetaItem>
            <MetaItem label={t('overview.submitted')}>
              <span className="text-foreground">
                <Timestamp value={submission.created_at} format="relative" />
              </span>
            </MetaItem>
            {submission.target_worker_id ? (
              <MetaItem label={t('submissionDetail.pinnedWorker')}>
                <Badge
                  variant="outline"
                  className="max-w-full font-mono text-primary"
                  title={t('submissionDetail.pinnedWorkerHint')}
                >
                  {submission.target_worker_id}
                </Badge>
              </MetaItem>
            ) : null}
            {result?.time_used != null && (
              <MetaItem label={t('result.timeHeader')}>
                <span className="font-mono tabular-nums text-foreground">
                  {t('result.timeValue', { value: result.time_used })}
                </span>
              </MetaItem>
            )}
            {result?.memory_used != null && (
              <MetaItem label={t('result.memoryHeader')}>
                <span className="font-mono tabular-nums text-foreground">
                  {formatKibibytes(result.memory_used)}
                </span>
              </MetaItem>
            )}
          </div>
        </div>
      </div>

      {/* Submission content */}
      <div className="rounded-lg border bg-card px-4 py-3">
        <SubmissionResult submission={submission} />
        {judgedWithConfigIssues && (
          <JudgementConfigIssuesNotice problemId={submission.problem_id} />
        )}
      </div>

      <SubmissionJudgementHistory
        submissionId={submission.id}
        scoring={scoringOf(submission.contest_type)}
      />
    </div>
  );
}

function MetaItem({
  label,
  children,
}: {
  label: string;
  children: React.ReactNode;
}) {
  return (
    <div className="min-w-0 space-y-0.5">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="[overflow-wrap:anywhere]">{children}</div>
    </div>
  );
}

function BackLink({ target }: { target: SubmissionReturnTarget | null }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const previousKey = usePreviousLocationKey();

  if (!target) {
    return (
      <span
        role="status"
        className="inline-flex items-center gap-1.5 text-sm text-muted-foreground"
      >
        <Loader2 className="h-4 w-4 animate-spin" />
        {t('admin.loading')}
      </span>
    );
  }

  return (
    <Link
      to={target.to}
      replace
      state={submissionReturnState(target)}
      onClick={(event) => {
        if (
          target.source &&
          previousKey === target.source.locationKey &&
          event.button === 0 &&
          !event.metaKey &&
          !event.ctrlKey &&
          !event.shiftKey &&
          !event.altKey
        ) {
          event.preventDefault();
          navigate(-1);
        }
      }}
      className="inline-flex items-center gap-1.5 text-sm text-muted-foreground hover:text-foreground transition-colors"
    >
      <ArrowLeft className="h-4 w-4" />
      {t(target.labelKey)}
    </Link>
  );
}
