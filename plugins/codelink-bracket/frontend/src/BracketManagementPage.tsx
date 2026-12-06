import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { PageLayout, Skeleton } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ArrowLeft } from 'lucide-react';
import { Link, useMatch, useNavigate } from 'react-router';

import { useBracket } from './hooks/useBracket';
import { MANAGEMENT_ROUTE } from './lib/links';
import { SetupPanel } from './SetupPanel';
import { StageSchedule } from './StageSchedule';

export function BracketManagementPage() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const authReady = useAuthReady();
  const api = useApiClient();
  const navigate = useNavigate();
  const route = useMatch(MANAGEMENT_ROUTE);
  const contestId = Number(route?.params.contestId);
  const validId = Number.isSafeInteger(contestId) && contestId > 0;
  const canManage = user?.permissions.includes(CONTEST_MANAGE) ?? false;
  const contest = useQuery({
    queryKey: [
      'codelink-bracket-management-contest',
      contestId,
      viewerCacheKey(user),
    ],
    enabled: authReady && validId && canManage,
    queryFn: async ({ signal }) => {
      const { data, error } = await api.GET('/contests/{id}', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
  });
  const bracket = useBracket(validId ? contestId : undefined, {
    enabled: canManage && contest.data?.contest_type === 'codelink-bracket',
  });
  if (!authReady)
    return (
      <div className="p-4 md:p-6">
        <Skeleton className="h-64" />
      </div>
    );
  if (!canManage)
    return (
      <p role="alert" className="p-4 text-sm text-muted-foreground md:p-6">
        {t('codelink-bracket.manage.forbidden')}
      </p>
    );
  if (
    !validId ||
    contest.isError ||
    (contest.data && contest.data.contest_type !== 'codelink-bracket')
  )
    return (
      <p role="alert" className="p-4 text-sm text-muted-foreground md:p-6">
        {t('codelink-bracket.manage.notFound')}
      </p>
    );
  if (!contest.data)
    return (
      <div className="p-4 md:p-6">
        <Skeleton className="h-64" />
      </div>
    );
  const home = `/contests/${contestId}`;
  return (
    <PageLayout
      pageId="codelink-bracket-manage"
      leading={
        <Link
          to={home}
          aria-label={t('codelink-bracket.manage.back')}
          className="inline-flex h-8 w-8 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <ArrowLeft className="h-4 w-4" />
        </Link>
      }
      title={t('codelink-bracket.manage.title')}
      subtitle={contest.data.title}
    >
      {bracket.data?.stages && (
        <StageSchedule
          stages={bracket.data.stages}
          thirdPlace={bracket.data.third_place_enabled ?? false}
        />
      )}
      <SetupPanel contestId={contestId} onClose={() => navigate(home)} />
    </PageLayout>
  );
}
