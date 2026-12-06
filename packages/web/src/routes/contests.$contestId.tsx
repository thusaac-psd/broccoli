import { parseApiError } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Slot } from '@broccoli/web-sdk/slot';
import { Outlet, useParams } from 'react-router';

import { NotFoundState } from '@/components/NotFoundState';
import { ClarificationNotices } from '@/features/clarification/components/ClarificationNotices';
import { ContestLiveRefresh } from '@/features/contest/components/ContestLiveRefresh';
import {
  ContestHeldBanner,
  ContestPausedBanner,
} from '@/features/contest/components/ContestPausedBanner';
import { ContestSlotProvider } from '@/features/contest/components/ContestSlotProvider';
import { useContestInfo } from '@/features/contest/hooks/use-contest-info';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle();

export default function ContestLayout() {
  const { contestId } = useParams();
  const id = Number(contestId);

  if (!contestId || Number.isNaN(id)) {
    return <Outlet />;
  }

  return <KnownContest contestId={id} />;
}

/**
 * The contest's pages, or one page saying it does not exist (deleted, never
 * created, or hidden from this viewer) in place of every page under it, so
 * an old link never opens a page whose every panel fails on its own.
 */
function KnownContest({ contestId: id }: { contestId: number }) {
  const { t } = useTranslation();
  const { error } = useContestInfo(id);
  if (parseApiError(error)?.code === 'NOT_FOUND') {
    return (
      <NotFoundState
        title={t('contests.notFound.title')}
        description={t('contests.notFound.desc')}
        backTo="/contests"
        backLabel={t('contests.notFound.back')}
      />
    );
  }

  return (
    <ContestSlotProvider contestId={id}>
      <ClarificationNotices contestId={id} />
      <ContestPausedBanner contestId={id} />
      <ContestHeldBanner contestId={id} />
      <ContestLiveRefresh contestId={id} />
      <Slot name="contest.layout" className="flex min-h-0 flex-1 flex-col">
        <Outlet />
      </Slot>
    </ContestSlotProvider>
  );
}
