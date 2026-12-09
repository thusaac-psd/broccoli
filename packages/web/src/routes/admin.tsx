import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  CONTEST_MANAGE,
  PROBLEM_CREATE,
  PROBLEM_EDIT,
  SUBMISSION_VIEW_ALL,
} from '@broccoli/web-sdk/permissions';
import { submissionViewKeys } from '@broccoli/web-sdk/submission';
import { Badge, QueryView } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ArrowRight } from 'lucide-react';
import { Link } from 'react-router';

import { ListSkeleton } from '@/components/ListSkeleton';
import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { getContestStatus } from '@/features/contest/utils/status';
import { SubmissionsTable } from '@/features/submission/components/SubmissionsTable';
import { canSeeDashboard } from '@/lib/admin-access';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('overview.title');

export default function OverviewPage() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const allowed = !!user && canSeeDashboard(user.permissions);
  // Each panel shows only to a viewer who may read its list: the dashboard
  // opens for any one of several permissions.
  const canListProblems =
    !!user &&
    (user.permissions.includes(PROBLEM_CREATE) ||
      user.permissions.includes(PROBLEM_EDIT));
  const canManageContests = !!user?.permissions.includes(CONTEST_MANAGE);

  const contestsQuery = useQuery({
    queryKey: ['overview-contests'],
    enabled: allowed,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests', {
        params: {
          query: {
            per_page: 5,
            sort_by: 'start_time',
            sort_order: 'desc',
          },
        },
      });
      if (error) throw error;
      return data.data;
    },
  });

  const problemsQuery = useQuery({
    queryKey: ['overview-problems'],
    enabled: allowed && canListProblems,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/problems', {
        params: {
          query: {
            per_page: 5,
            sort_by: 'created_at',
            sort_order: 'desc',
          },
        },
      });
      if (error) throw error;
      return data.data;
    },
  });

  const submissionsQuery = useQuery({
    queryKey: submissionViewKeys.list('overview', user?.id),
    enabled: allowed,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/submissions', {
        params: {
          query: {
            per_page: 5,
            sort_by: 'created_at',
            sort_order: 'desc',
          },
        },
      });
      if (error) throw error;
      return data.data;
    },
  });

  // A viewer the sidebar shows no Dashboard to gets the no-access page, not
  // panels that each fail on their own.
  if (!allowed) return <Unauthorized />;

  return (
    <PageLayout pageId="overview" title={t('overview.title')}>
      <div className="grid gap-4 md:grid-cols-2">
        <OverviewPanel
          title={t('overview.contests')}
          viewAll={
            canManageContests
              ? { to: '/contests', label: t('overview.viewAll') }
              : undefined
          }
        >
          <QueryView
            query={contestsQuery}
            loading={<ListSkeleton />}
            isEmpty={(list) => list.length === 0}
            empty={<PanelEmpty>{t('overview.noContests')}</PanelEmpty>}
          >
            {(contests) => (
              <ul className="divide-y">
                {contests.map((contest) => {
                  const status = getContestStatus(contest, t);
                  return (
                    <li
                      key={contest.id}
                      className="flex items-center justify-between gap-2 px-3 py-2"
                    >
                      <Link
                        to={`/contests/${contest.id}`}
                        className="truncate text-sm hover:text-primary hover:underline"
                      >
                        {contest.title}
                      </Link>
                      <Badge variant={status.variant} className="shrink-0">
                        {status.label}
                      </Badge>
                    </li>
                  );
                })}
              </ul>
            )}
          </QueryView>
        </OverviewPanel>

        {canListProblems && (
          <OverviewPanel
            title={t('overview.problems')}
            viewAll={{ to: '/problems', label: t('overview.viewAll') }}
          >
            <QueryView
              query={problemsQuery}
              loading={<ListSkeleton />}
              isEmpty={(list) => list.length === 0}
              empty={<PanelEmpty>{t('overview.noProblems')}</PanelEmpty>}
            >
              {(problems) => (
                <ul className="divide-y">
                  {problems.map((problem) => (
                    <li
                      key={problem.id}
                      className="flex items-center justify-between gap-2 px-3 py-2"
                    >
                      <div className="flex min-w-0 items-center gap-2">
                        <span className="shrink-0 font-mono text-xs text-muted-foreground">
                          #{problem.id}
                        </span>
                        <Link
                          to={`/problems/${problem.id}`}
                          className="truncate text-sm hover:text-primary hover:underline"
                        >
                          {problem.title}
                        </Link>
                      </div>
                      <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
                        {t('result.timeValue', { value: problem.time_limit })}
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </QueryView>
          </OverviewPanel>
        )}

        {user && (
          <OverviewPanel
            className="md:col-span-2"
            title={t('overview.recentSubmissions')}
            viewAll={
              user.permissions.includes(SUBMISSION_VIEW_ALL)
                ? { to: '/admin/submissions', label: t('overview.viewAll') }
                : undefined
            }
          >
            <QueryView
              query={submissionsQuery}
              loading={<ListSkeleton />}
              isEmpty={(list) => list.length === 0}
              empty={<PanelEmpty>{t('overview.noSubmissions')}</PanelEmpty>}
            >
              {(submissions) => (
                <SubmissionsTable
                  submissions={submissions}
                  columns={SubmissionsTable.fullColumns}
                  expandable={false}
                  linkBuilder={(sub) =>
                    sub.contest_id
                      ? `/contests/${sub.contest_id}/submissions/${sub.id}`
                      : `/submissions/${sub.id}`
                  }
                />
              )}
            </QueryView>
          </OverviewPanel>
        )}
      </div>
    </PageLayout>
  );
}

/** A bordered section: a one-line header and its rows, no inner padding. */
function OverviewPanel({
  title,
  viewAll,
  className,
  children,
}: {
  title: string;
  viewAll?: { to: string; label: string };
  className?: string;
  children: React.ReactNode;
}) {
  return (
    <section className={`overflow-hidden rounded-lg border ${className ?? ''}`}>
      <header className="flex items-center justify-between gap-2 border-b bg-muted/40 px-3 py-2">
        <h2 className="text-sm font-semibold">{title}</h2>
        {viewAll && (
          <Link
            to={viewAll.to}
            className="inline-flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground"
          >
            {viewAll.label}
            <ArrowRight className="size-3" aria-hidden />
          </Link>
        )}
      </header>
      {children}
    </section>
  );
}

function PanelEmpty({ children }: { children: React.ReactNode }) {
  return <p className="px-3 py-2 text-sm text-muted-foreground">{children}</p>;
}
