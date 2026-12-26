import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useEffect } from 'react';
import { toast } from 'sonner';

import { LeaveDialog } from '@/components/LeaveDialog';
import { useLeaveGuard } from '@/hooks/use-leave-guard';

/**
 * What leaving an import would lose: it is running, and the passwords it
 * makes are shown only at its end, or it has shown them and they are not
 * downloaded.
 */
export type ImportHold = 'running' | 'unsaved' | null;

/**
 * Keeps the page an import is on while `hold` says it would lose passwords:
 * a running import holds it, and passwords not downloaded are asked about.
 */
export function PasswordsLeaveGuard({ hold }: { hold: ImportHold }) {
  const { t } = useTranslation();
  const blocker = useLeaveGuard(hold !== null);
  const waits = hold === 'running' && blocker.state === 'blocked';
  useEffect(() => {
    if (!waits) return;
    toast.info(t('admin.importTeams.waitToClose'), { id: 'import-running' });
    blocker.reset?.();
  }, [waits, blocker, t]);
  if (hold !== 'unsaved') return null;
  return (
    <LeaveDialog
      blocker={blocker}
      title={t('users.create.closeUnsavedTitle')}
      description={t('users.create.closeUnsavedDesc')}
      stay={t('common.cancel')}
      leave={t('users.create.closeUnsaved')}
    />
  );
}
