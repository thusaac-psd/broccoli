import { useTranslation } from '@broccoli/web-sdk/i18n';
import { AttentionItem } from '@broccoli/web-sdk/ui';
import { Printer } from 'lucide-react';
import { Link } from 'react-router';

import { useStations } from './hooks/useStations';
import { printQueuePath } from './lib/links';
import { heldUp } from './lib/printers';

/**
 * Printing that needs a person, among what needs attention in the contest:
 * a printer that stalled with the contest's jobs, or jobs no station takes.
 * A queue that moves is nobody's task.
 */
export function PrintsHeldUp({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { data } = useStations(contestId);
  const problem = data && heldUp(data);
  if (!problem) return null;
  return (
    <AttentionItem
      icon={Printer}
      label={
        problem.kind === 'stalled'
          ? t('print.attention.stalled', { count: problem.printers.length })
          : t('print.attention.noStation', { count: problem.jobs })
      }
      detail={
        problem.kind === 'stalled'
          ? problem.printers.join(t('print.attention.separator'))
          : undefined
      }
      urgent
    >
      <Link to={printQueuePath(contestId)} />
    </AttentionItem>
  );
}
