import { serverNow, useApiClient } from '@broccoli/web-sdk/api';
import { type Contest, contestPollPace } from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { usePluginRegistry } from '@broccoli/web-sdk/plugin';
import { ContestSlotContext, Slot } from '@broccoli/web-sdk/slot';
import { QueryView, Skeleton } from '@broccoli/web-sdk/ui';
import { useMemo } from 'react';
import { useParams } from 'react-router';

import { PageLayout } from '@/components/PageLayout';
import { PluginOutageNotice } from '@/features/contest/components/PluginOutageNotice';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('contest.publicRanking.title');

/**
 * A contest's results for anyone, signed in or not, while the contest
 * publishes them (`public_results`): its scoreboard, as the contest's type
 * draws it in the `ranking.content` slot. What the board shows a spectator
 * is the contest type's to decide, as it is for any viewer who is neither a
 * participant nor an organizer.
 */
export default function PublicRankingPage() {
  const { t } = useTranslation();
  const contestId = Number(useParams().contestId);
  const apiClient = useApiClient();
  // Until plugins have loaded nothing can be said; after, an empty slot
  // means this contest's type shows no scoreboard.
  const { isLoading } = usePluginRegistry();
  const query = useLiveQuery({
    queryKey: ['contest-spectate', contestId],
    enabled: Number.isFinite(contestId),
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET('/contests/{id}/spectate', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
    // The board paces itself on the contest's phase, so the contest turns
    // over when its phase does; an edit, a pause or a resume is heard, where
    // the viewer may hear the contest (a spectator who may not polls).
    pace: (contest: Contest | undefined, live) =>
      contest ? contestPollPace(contest, serverNow(), undefined, live) : false,
    live: {
      channel: contestChannel(contestId),
      livePace: null,
    },
    // Opened before the contest is activated, it fills in once it is.
    opensLater: true,
  });
  const contest = query.data ?? null;
  const slot = useMemo(
    () => ({
      contestId,
      contestType: contest?.contest_type ?? null,
      contest,
    }),
    [contestId, contest],
  );

  return (
    <PageLayout
      pageId="public-ranking"
      title={contest?.title ?? t('ranking.title')}
      contentClassName="flex flex-col gap-6"
    >
      <QueryView
        query={query}
        loading={<Skeleton className="h-64 w-full" />}
        notFound={t('contest.publicRanking.notFound')}
        failure={t('contests.loadFailed')}
      >
        {(contest) =>
          contest.plugin_outage ? (
            <PluginOutageNotice outage={contest.plugin_outage} />
          ) : (
            <ContestSlotContext value={slot}>
              <Slot name="ranking.content" as="div" className="w-full">
                {isLoading ? (
                  <Skeleton className="h-64 w-full" />
                ) : (
                  <div className="rounded-lg border border-dashed p-8 text-center text-sm text-muted-foreground">
                    {t('ranking.unavailable')}
                  </div>
                )}
              </Slot>
            </ContestSlotContext>
          )
        }
      </QueryView>
    </PageLayout>
  );
}
