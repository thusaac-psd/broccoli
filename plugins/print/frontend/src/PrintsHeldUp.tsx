import { useAuth } from '@broccoli/web-sdk/auth';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { AttentionItem } from '@broccoli/web-sdk/ui';
import { Printer } from 'lucide-react';
import { Link } from 'react-router';

import { useStations } from './hooks/useStations';
import { printQueuePath } from './lib/links';
import { stalledPrinters, unservedJobs } from './lib/printers';

/**
 * Printing that needs a person, among what needs attention in the contest: a
 * printer that stalled with the contest's jobs, jobs no station takes, prints
 * that failed, and, for those who may approve, jobs awaiting approval. A queue
 * that moves is nobody's task.
 */
export function PrintsHeldUp({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { user } = useAuth();
  const { data } = useStations(contestId);
  if (!data) return null;
  const canApprove = user?.permissions.includes(CONTEST_MANAGE) ?? false;
  const stalled = stalledPrinters(data);
  const unserved = unservedJobs(data);
  const rooms = unserved.rooms.map((r) => r ?? t('print.unserved.noRoom'));

  return (
    <>
      {stalled.length > 0 && (
        <AttentionItem
          icon={Printer}
          label={t('print.attention.stalled', { count: stalled.length })}
          detail={format.list(stalled)}
          urgent
        >
          <Link to={printQueuePath(contestId)} />
        </AttentionItem>
      )}
      {unserved.jobs > 0 && (
        <AttentionItem
          icon={Printer}
          label={
            data.data.some((s) => s.online)
              ? t('print.attention.unserved', { count: unserved.jobs })
              : t('print.attention.noStation', { count: unserved.jobs })
          }
          detail={
            unserved.rooms.some((r) => r !== null)
              ? format.list(rooms)
              : undefined
          }
          urgent
        >
          <Link to={printQueuePath(contestId)} />
        </AttentionItem>
      )}
      {data.failed_jobs > 0 && (
        <AttentionItem
          icon={Printer}
          label={t('print.attention.failed', { count: data.failed_jobs })}
          urgent
        >
          <Link to={printQueuePath(contestId, 'failed')} />
        </AttentionItem>
      )}
      {canApprove && data.approval_jobs > 0 && (
        <AttentionItem
          icon={Printer}
          label={t('print.attention.approval', { count: data.approval_jobs })}
        >
          <Link to={printQueuePath(contestId, 'pending_approval')} />
        </AttentionItem>
      )}
    </>
  );
}
