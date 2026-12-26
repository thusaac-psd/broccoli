/**
 * Shows submission count / limit on the problem detail sidebar.
 * Hidden when no limit is configured (unlimited) or plugin is not enabled.
 */
import { nothingForThisViewer, usePluginApi } from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  contestChannel,
  SITE_CHANNEL,
  useLiveQuery,
} from '@broccoli/web-sdk/live';
import { type ConfigSource, configSourceLabel } from '@broccoli/web-sdk/plugin';
import { useSubmitGate } from '@broccoli/web-sdk/submission';
import { QueryErrorState, RefreshFailedNotice } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';

interface Props {
  submission?: { id: number; status: string } | null;
  contestId?: number;
  problemId?: number;
}

interface LimitStatus {
  enabled?: boolean;
  submissions_made: number;
  max_submissions: number;
  remaining: number | null;
  unlimited: boolean;
  source: ConfigSource;
}

/** How often a page whose viewer has none left asks whether staff gave more. */
const USED_UP_POLL_MS = 30_000;

const ROUTES = '/api/plugins/submission-limit';

/** Whether the viewer has no submission left, which closes Submit. */
function usedUp(status: LimitStatus | null | undefined): boolean {
  return (
    status?.enabled === true && !status.unlimited && status.remaining === 0
  );
}

export function SubmissionLimitStatus({
  submission,
  contestId,
  problemId,
}: Props) {
  const api = usePluginApi('submission-limit');
  const { user } = useAuth();
  const authReady = useAuthReady();
  const { t } = useTranslation();
  const queryClient = useQueryClient();

  const viewerKey = viewerCacheKey(user);
  const query = useLiveQuery({
    queryKey: [
      'submission-limit-status',
      contestId ?? null,
      problemId,
      viewerKey,
    ],
    enabled: authReady && !!user && problemId !== undefined,
    // A viewer the route refuses (one who does not take part in the
    // contest) has no limit: nothing to show.
    queryFn: () =>
      api
        .get<LimitStatus>(
          contestId
            ? `${ROUTES}/contests/${contestId}/problems/${problemId}/status`
            : `${ROUTES}/problems/${problemId}/status`,
        )
        .catch(nothingForThisViewer),
    // No event tells of a raised limit, which opens Submit again. A lowered
    // one the server's own check answers.
    pace: (status) => (usedUp(status) ? USED_UP_POLL_MS : false),
    // A submission made in another tab, or by a teammate on this account.
    live: {
      channel: contestId ? contestChannel(contestId) : SITE_CHANNEL,
      topics: 'submission',
      spreadMs: 0,
      livePace: null,
    },
  });
  const view = useQueryState(query);
  const { data: status } = query;

  // A new submission of this problem uses up one more.
  const submissionId = submission?.id;
  const seenSubmission = useRef(submissionId);
  useEffect(() => {
    if (seenSubmission.current === submissionId) return;
    seenSubmission.current = submissionId;
    void queryClient.invalidateQueries({
      queryKey: [
        'submission-limit-status',
        contestId ?? null,
        problemId,
        viewerKey,
      ],
    });
  }, [queryClient, submissionId, contestId, problemId, viewerKey]);

  useSubmitGate(
    'submission-limit',
    usedUp(status),
    t('submission-limit.reached'),
  );

  if (!problemId) return null;
  if (view.status === 'error') {
    return (
      <div className="rounded-lg border border-border bg-card p-4">
        <QueryErrorState state={view} />
      </div>
    );
  }
  if (!status) return null;

  if (status.enabled === false || status.unlimited) return null;

  const { submissions_made, max_submissions, remaining } = status;
  const sourceLabel = configSourceLabel(status.source, t);
  const pct = Math.min((submissions_made / max_submissions) * 100, 100);

  return (
    <div className="rounded-lg border border-border p-4 bg-card">
      <div className="text-sm font-semibold mb-3">
        {t('submission-limit.submissions')}
      </div>

      <div className="flex justify-between items-baseline mb-1.5">
        <span
          className={cn(
            'font-mono tabular-nums text-sm',
            remaining === 0 ? 'text-red-500' : 'text-foreground',
          )}
        >
          {submissions_made} / {max_submissions}
        </span>
        {remaining !== null && remaining > 0 && (
          <span className="text-xs text-muted-foreground">
            {t('submission-limit.remaining', { count: remaining })}
          </span>
        )}
        {remaining === 0 && (
          <span className="text-xs text-red-500 font-medium">
            {t('submission-limit.reached')}
          </span>
        )}
      </div>
      <div className="h-1 rounded-sm bg-muted overflow-hidden">
        <div
          className={cn(
            'h-full rounded-sm transition-[width] duration-300 ease-out',
            remaining === 0
              ? 'bg-red-500'
              : remaining !== null &&
                  remaining <= Math.ceil(max_submissions * 0.1)
                ? 'bg-amber-500'
                : 'bg-primary',
          )}
          style={{ width: `${pct}%` }}
        />
      </div>
      {sourceLabel && (
        <div className="mt-1.5 text-xs text-muted-foreground opacity-60">
          ({sourceLabel})
        </div>
      )}
      {view.status === 'data' && view.refreshError != null && (
        <RefreshFailedNotice retry={view.retry} className="mt-2" />
      )}
    </div>
  );
}
