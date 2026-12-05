import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_EXPORT } from '@broccoli/web-sdk/permissions';
import { Button } from '@broccoli/web-sdk/ui';
import { Plus } from 'lucide-react';
import { useState } from 'react';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { ArchivesTable } from '@/features/archive/components/ArchivesTable';
import { NewArchiveDialog } from '@/features/archive/components/NewArchiveDialog';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('archives.title');

export default function AdminArchivesPage() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const [creating, setCreating] = useState(false);

  // The table polls, so it mounts only for a viewer who may read it.
  if (!user || !user.permissions.includes(CONTEST_EXPORT)) {
    return <Unauthorized />;
  }

  return (
    <PageLayout
      pageId="admin-archives"
      title={t('archives.title')}
      actions={
        <Button size="sm" onClick={() => setCreating(true)}>
          <Plus className="mr-1 h-4 w-4" />
          {t('archives.new')}
        </Button>
      }
    >
      <ArchivesTable />
      <NewArchiveDialog open={creating} onOpenChange={setCreating} />
    </PageLayout>
  );
}
