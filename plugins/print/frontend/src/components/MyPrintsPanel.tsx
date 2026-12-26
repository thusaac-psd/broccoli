import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  contestChannel,
  SITE_CHANNEL,
  useLiveQuery,
} from '@broccoli/web-sdk/live';
import { QueryLoading, QueryView } from '@broccoli/web-sdk/ui';
import { Printer } from 'lucide-react';

import { LIMITS } from '../contract.gen';
import { MY_JOBS_KEY } from '../hooks/useAnnouncePrinted';
import { usePrintApi } from '../hooks/usePrintApi';
import { usePrintSettings } from '../hooks/usePrintSettings';
import type { PrintJob } from '../types';
import { StatusPill } from './StatusPill';

interface Props {
  contestId?: number;
}

export function MyPrintsPanel({ contestId }: Props) {
  const { t } = useTranslation();
  const api = usePrintApi();

  const query = useLiveQuery({
    queryKey: [...MY_JOBS_KEY, contestId],
    queryFn: () => api.myJobs(contestId),
    enabled: !!contestId,
    pace: 10_000,
    // Each move of the viewer's own jobs is told to them alone, at once:
    // in the job's contest, or on the site for a job outside any.
    live: {
      channel: contestId ? contestChannel(contestId) : SITE_CHANNEL,
      topics: 'print.jobs',
      spreadMs: 0,
    },
  });

  const jobs: PrintJob[] = query.data?.data ?? [];
  const settings = usePrintSettings(contestId);

  // Where printing is off there is nothing to send, so the panel shows only
  // to list jobs sent before it was turned off.
  if (!settings.enabled && jobs.length === 0) return null;

  return (
    <div className="rounded-lg border border-border bg-card">
      <div className="flex items-center gap-2 border-b border-border px-3 py-2">
        <Printer className="h-3.5 w-3.5 text-muted-foreground" />
        <span className="text-xs font-medium text-foreground">
          {t('print.myPrints.title')}
        </span>
        {jobs.length > 0 && (
          <span className="ml-auto text-xs text-muted-foreground tabular-nums">
            {jobs.length}
          </span>
        )}
      </div>
      <QueryView
        query={query}
        idle={
          <p className="px-3 py-2 text-xs text-muted-foreground">
            {t('print.myPrints.noContest')}
          </p>
        }
        loading={<QueryLoading className="p-3" />}
        failure={t('print.myPrints.loadFailed')}
        isEmpty={(resp) => resp.data.length === 0}
        empty={
          <p className="px-3 py-2 text-xs text-muted-foreground">
            {t('print.myPrints.empty')}
          </p>
        }
      >
        {(resp) => (
          <div className="divide-y divide-border">
            {resp.data.slice(0, 5).map((job) => (
              <div
                key={job.id}
                className="flex flex-wrap items-center gap-x-2 gap-y-0.5 px-3 py-1.5 text-xs"
              >
                <span className="w-8 shrink-0 text-muted-foreground tabular-nums">
                  #{job.id}
                </span>
                <span className="min-w-0 flex-1 truncate text-foreground">
                  {job.filename}
                </span>
                <StatusPill status={job.status} />
                {job.status === 'failed' && (
                  <p className="basis-full text-red-600 dark:text-red-400">
                    {t('print.myPrints.failed')}
                  </p>
                )}
                {job.ahead !== null && (
                  <p className="basis-full text-muted-foreground tabular-nums">
                    {job.ahead >= LIMITS.AHEAD_MAX
                      ? t('print.myPrints.aheadMany', {
                          count: LIMITS.AHEAD_MAX,
                        })
                      : t('print.myPrints.ahead', { count: job.ahead })}
                  </p>
                )}
              </div>
            ))}
          </div>
        )}
      </QueryView>
    </div>
  );
}
