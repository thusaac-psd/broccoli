import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import type { ContestSummary } from '@broccoli/web-sdk/contest';
import { UNOPENED_POLL_MS, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import { QueryErrorState, QueryLoading } from '@broccoli/web-sdk/ui';
import { keepPreviousData, useQueryClient } from '@tanstack/react-query';
import { type ComponentProps, useEffect } from 'react';
import { Navigate } from 'react-router';

import { ListSkeleton } from '@/components/ListSkeleton';
import { GuestWelcome } from '@/features/auth/components/GuestWelcome';
import { ContestSelector } from '@/features/contest/components/ContestSelector';
import { useContest } from '@/features/contest/contexts/contest-context';
import { useTableSearchParams } from '@/hooks/use-table-search-params';
import { canSeeDashboard } from '@/lib/admin-access';
import { type RouteHandle } from '@/lib/route-title';

/** The home page is the app itself: the tab shows just its name. */
export const handle: RouteHandle = {};

interface ContestList {
  data: ContestSummary[];
  pagination: ComponentProps<typeof ContestSelector>['pagination'];
}

const CONTESTS_PER_PAGE = 20;

export default function Index() {
  const { t } = useTranslation();
  const { user, isLoading: sessionLoading } = useAuth();
  const apiClient = useApiClient();
  const { contestId, setContest } = useContest();

  // The contests a contestant may enter, a page at a time from the server:
  // running, then upcoming, each soonest start first, then ended, latest
  // first (the server's order for `phase`, which takes no `sort_order`). The
  // page and the search live in the URL, so Back returns to them.
  const {
    state: { page, search },
    setPage,
    setSearch,
  } = useTableSearchParams({ defaultSortBy: 'phase' });
  const contestsQuery = useLiveQuery({
    queryKey: ['dashboard-contests', page, search],
    enabled: !!user,
    placeholderData: keepPreviousData,
    // Asked afresh on every visit: the page sends a viewer with one contest
    // straight into it, and a cached answer from before a second contest
    // opened would keep sending them back into the first.
    refetchOnMount: 'always',
    // Someone who arrived before any contest opened sees it once one does.
    pace: (data: ContestList | undefined) =>
      !search && data?.pagination.total === 0 ? UNOPENED_POLL_MS : false,
    live: { pollOnly: 'a contest opens with time, not with an event' },
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests', {
        params: {
          query: {
            page,
            per_page: CONTESTS_PER_PAGE,
            sort_by: 'phase',
            search: search || undefined,
          },
        },
      });
      if (error) throw error;
      return data;
    },
  });

  // Empty means no contest at all; a search that matches none still shows
  // the list, so the search can be changed.
  const list = useQueryState(
    contestsQuery,
    (result) => !search && result.pagination.total === 0,
  );
  const contestPage = list.status === 'data' ? list.data : undefined;

  const isStaff = !!user && canSeeDashboard(user.permissions);
  const onlyContest =
    !isStaff &&
    !search &&
    contestsQuery.isFetchedAfterMount &&
    contestPage?.pagination.total === 1
      ? contestPage.data[0]
      : null;
  // A cached single contest waits for the fresh answer before redirecting.
  const awaitingFreshList =
    !isStaff &&
    !search &&
    !contestsQuery.isFetchedAfterMount &&
    contestPage?.pagination.total === 1;

  // The sidebar links this page only while there is more than one contest:
  // a fresh total here tells it at once when a second one opens.
  const queryClient = useQueryClient();
  const freshTotal =
    !search && contestsQuery.isFetchedAfterMount
      ? contestPage?.pagination.total
      : undefined;
  useEffect(() => {
    if (freshTotal !== undefined) {
      queryClient.setQueryData(['dashboard-contests', 'count'], freshTotal);
    }
  }, [freshTotal, queryClient]);

  // Remember the only contest, so the sidebar keeps showing it.
  useEffect(() => {
    if (onlyContest && contestId !== onlyContest.id) {
      setContest(onlyContest.id, onlyContest.title);
    }
  }, [onlyContest, contestId, setContest]);

  // Redirects render as `<Navigate>`, never as an effect that calls
  // `navigate`: this page stays mounted while the navigation is pending, and
  // an effect that re-ran on each of those renders would navigate again and
  // again.
  if (isStaff) {
    return <Navigate to="/admin" replace />;
  }

  // Nobody is known until the session is restored.
  if (sessionLoading) {
    return <QueryLoading className="p-6" />;
  }

  // Not logged in
  if (!user) {
    return <GuestWelcome />;
  }

  if (
    list.status === 'loading' ||
    list.status === 'idle' ||
    awaitingFreshList
  ) {
    return (
      <div className="flex flex-col gap-6 p-6">
        <h1 className="text-2xl font-bold">{t('homepage.title')}</h1>
        <ListSkeleton />
      </div>
    );
  }

  // With a single contest there is nothing to select on this page, so
  // always go to its dashboard (even when it is already selected, e.g. after
  // clicking the logo link to `/`).
  if (onlyContest) {
    return <Navigate to={`/contests/${onlyContest.id}`} replace />;
  }

  if (list.status === 'error') {
    return (
      <div className="flex flex-col gap-6 p-6">
        <h1 className="text-2xl font-bold">{t('homepage.title')}</h1>
        <QueryErrorState state={list} />
      </div>
    );
  }

  if (!contestPage) {
    return (
      <div className="flex min-h-[60vh] flex-col items-center justify-center px-4 text-center">
        <h1 className="text-xl font-semibold tracking-tight">
          {t('homepage.title')}
        </h1>
        <p className="mt-1 max-w-md text-sm text-muted-foreground">
          {t('homepage.noContests')}
        </p>
      </div>
    );
  }

  // Multiple contests: always show the selector, even when a contest is
  // already selected, so this page can be used to switch contests (the
  // sidebar links here for exactly that purpose).
  return (
    <div className="mx-auto w-full min-w-0 max-w-2xl p-4 md:p-6">
      <ContestSelector
        contests={contestPage.data}
        pagination={contestPage.pagination}
        onPageChange={setPage}
        search={search}
        onSearchChange={setSearch}
        loading={contestsQuery.isFetching}
      />
    </div>
  );
}
