import { useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_ASSIST, CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { QueryErrorState } from '@broccoli/web-sdk/ui';
import { useParams } from 'react-router';

import { Markdown } from '@/components/Markdown';
import { PageLayout } from '@/components/PageLayout';
import { ContestAdminActions } from '@/features/contest/components/ContestAdminActions';
import { ContestAttachmentsCard } from '@/features/contest/components/ContestAttachmentsCard';
import { ContestAttentionCard } from '@/features/contest/components/ContestAttentionCard';
import { ContestCountdown } from '@/features/contest/components/ContestCountdown';
import { ContestEnrollCard } from '@/features/contest/components/ContestEnrollCard';
import { ContestProblemsCard } from '@/features/contest/components/ContestProblemsCard';
import { PluginOutageNotice } from '@/features/contest/components/PluginOutageNotice';
import { useContestEnroll } from '@/features/contest/hooks/use-contest-enroll';
import { useContestInfo } from '@/features/contest/hooks/use-contest-info';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle();

export default function ContestOverviewPage() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { contestId } = useParams();
  const id = Number(contestId);
  const { contest, query: contestQuery } = useContestInfo(id);
  const contestState = useQueryState(contestQuery);
  const canManageContest = !!user?.permissions.includes(CONTEST_MANAGE);
  // Runners work the contest without reading its problems or files, so
  // their overview leaves those sections out rather than showing them empty.
  const assistsOnly =
    !canManageContest && !!user?.permissions.includes(CONTEST_ASSIST);
  const isStaff = canManageContest || assistsOnly;
  const enrollState = useContestEnroll({
    contestId: id,
    contest,
    canManageContest,
  });

  if (!contestId || Number.isNaN(id)) {
    return (
      <div className="flex flex-col gap-4 p-6">
        <h1 className="text-2xl font-bold">{t('contests.notFound')}</h1>
      </div>
    );
  }

  if (contestState.status === 'error') {
    return (
      <PageLayout pageId="contest-overview" title={t('contests.title')}>
        <QueryErrorState
          state={contestState}
          notFound={t('contests.notFound')}
          failure={t('contests.loadFailed')}
        />
      </PageLayout>
    );
  }

  return (
    <PageLayout
      pageId="contest-overview"
      title={contest?.title ?? t('contests.title')}
      contentClassName="flex flex-col gap-4"
    >
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-[1fr_20rem]">
        <div className="min-w-0 space-y-4">
          <PluginOutageNotice outage={contest?.plugin_outage} />
          {contest?.description && <Markdown>{contest.description}</Markdown>}
          {isStaff && contest && <ContestAttentionCard contest={contest} />}
          {!assistsOnly && <ContestProblemsCard contestId={id} />}
        </div>
        <div className="h-fit space-y-4">
          <ContestCountdown />
          {enrollState.canShowEnrollCard && (
            <ContestEnrollCard
              onEnroll={enrollState.enroll}
              isPending={enrollState.isPending}
            />
          )}
          {enrollState.canShowUnregisterButton && (
            <ContestEnrollCard
              onEnroll={enrollState.enroll}
              isPending={enrollState.isPending}
              onUnregister={enrollState.unregister}
              isUnregistering={enrollState.isUnregistering}
              showUnregister
            />
          )}
          <ContestAdminActions />
          {!assistsOnly && <ContestAttachmentsCard contestId={id} />}
        </div>
      </div>
    </PageLayout>
  );
}
