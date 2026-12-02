import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_EXPORT } from '@broccoli/web-sdk/permissions';
import { Archive } from 'lucide-react';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { ArchivesTable } from '@/features/archive/components/ArchivesTable';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('archives.title');

export default function AdminArchivesPage() {
  const { t } = useTranslation();
  const { user } = useAuth();

  // The table polls, so it mounts only for a viewer who may read it.
  if (!user || !user.permissions.includes(CONTEST_EXPORT)) {
    return <Unauthorized />;
  }

  return (
    <PageLayout
      pageId="admin-archives"
      title={t('archives.title')}
      subtitle={t('archives.subtitle')}
      icon={<Archive className="h-6 w-6 text-primary" />}
    >
      <ArchivesTable />
    </PageLayout>
  );
}
