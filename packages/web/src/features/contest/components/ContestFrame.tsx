import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_ASSIST, CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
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
import { useContestMissing } from '@/features/contest/hooks/use-contest-info';

/**
 * Every page under `/contests/:contestId`, the host's and any a plugin adds:
 * the contest's notices, pause banners and live refresh around the page, or
 * one page saying the contest does not exist (deleted, never created, or
 * hidden from this viewer) in its place, so an old link never opens a page
 * whose every panel fails on its own.
 *
 * A plugin page (`pluginPage`) still opens for staff who assist but do not
 * manage contests, such as runners: the server shows them a contest only
 * inside its activation window, yet they open their balloon and print pages
 * before it to check them. Those pages read the contest themselves, under
 * their own rules.
 */
export function ContestFrame({
  contestId,
  pluginPage = false,
  children,
}: {
  contestId: number;
  pluginPage?: boolean;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const missing = useContestMissing(contestId);
  const assistsOnly =
    !!user?.permissions.includes(CONTEST_ASSIST) &&
    !user.permissions.includes(CONTEST_MANAGE);
  if (missing && pluginPage && assistsOnly) {
    return (
      <ContestSlotProvider contestId={contestId}>
        {children}
      </ContestSlotProvider>
    );
  }
  if (missing) {
    return (
      <NotFoundState
        title={t('contests.notFound.title')}
        description={t('contests.notFound.desc')}
        // The contest list is a managers' page; everyone else picks a
        // contest from the home page.
        backTo={user?.permissions.includes(CONTEST_MANAGE) ? '/contests' : '/'}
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
