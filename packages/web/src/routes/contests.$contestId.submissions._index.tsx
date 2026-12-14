import { currentPath, signInPath, useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, QueryLoading } from '@broccoli/web-sdk/ui';
import { LogIn } from 'lucide-react';
import { Link, useParams } from 'react-router';

import { PageLayout } from '@/components/PageLayout';
import { ContestSubmissions } from '@/features/submission/components/ContestSubmissions';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle('sidebar.submissions');

export default function ContestSubmissionsPage() {
  const { t } = useTranslation();
  const { contestId } = useParams();
  const { user, isLoading: sessionLoading } = useAuth();
  const id = Number(contestId);

  if (!contestId || Number.isNaN(id)) {
    return (
      <div className="flex flex-col gap-4 p-6">
        <h1 className="text-2xl font-bold">{t('contests.notFound')}</h1>
      </div>
    );
  }

  if (sessionLoading) {
    return <QueryLoading className="p-6" />;
  }

  return (
    <PageLayout pageId="contest-submissions" title={t('sidebar.submissions')}>
      {user ? (
        <ContestSubmissions contestId={id} />
      ) : (
        <div className="flex flex-col items-center justify-center py-16 text-center">
          <LogIn className="h-10 w-10 text-muted-foreground mb-4" />
          <p className="text-muted-foreground mb-4">
            {t('auth.loginToViewSubmissions')}
          </p>
          <Button asChild>
            <Link to={signInPath(currentPath())}>{t('nav.signIn')}</Link>
          </Button>
        </div>
      )}
    </PageLayout>
  );
}
