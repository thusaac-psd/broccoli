import { parseApiError } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Slot } from '@broccoli/web-sdk/slot';
import type { ReactNode } from 'react';

import { NotFoundState } from '@/components/NotFoundState';
import { ClarificationNotices } from '@/features/clarification/components/ClarificationNotices';
import { ContestLiveRefresh } from '@/features/contest/components/ContestLiveRefresh';
import {
  ContestHeldBanner,
  ContestPausedBanner,
} from '@/features/contest/components/ContestPausedBanner';
import { ContestSlotProvider } from '@/features/contest/components/ContestSlotProvider';
import { useContestInfo } from '@/features/contest/hooks/use-contest-info';

/**
 * Every page under `/contests/:contestId`, the host's and any a plugin adds:
 * the contest's notices, pause banners and live refresh around the page, or
 * one page saying the contest does not exist (deleted, never created, or
 * hidden from this viewer) in its place, so an old link never opens a page
 * whose every panel fails on its own.
 */
export function ContestFrame({
  contestId,
  children,
}: {
  contestId: number;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const { error } = useContestInfo(contestId);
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
    <ContestSlotProvider contestId={contestId}>
      <ClarificationNotices contestId={contestId} />
      <ContestPausedBanner contestId={contestId} />
      <ContestHeldBanner contestId={contestId} />
      <ContestLiveRefresh contestId={contestId} />
      <Slot name="contest.layout" className="flex min-h-0 flex-1 flex-col">
        {children}
      </Slot>
    </ContestSlotProvider>
  );
}
