import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SidebarNavItem } from '@broccoli/web-sdk/ui';
import { Printer } from 'lucide-react';
import { Link, useLocation } from 'react-router';

import { usePrintSummary } from './hooks/usePrintSummary';
import { printQueuePath } from './lib/links';

/**
 * The contest's print queue in its sidebar's Staff section, with how many
 * jobs wait. The slot's `contest:assist` permission shows it to the people
 * working the venue. It leaves the sidebar where the contest does not print
 * and no job is left waiting; a summary that failed to load hides only the
 * count.
 */
export function PrintNavItem({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const summary = useQueryState(usePrintSummary(contestId));
  if (contestId === undefined) return null;
  const path = printQueuePath(contestId);
  const active = pathname === path;
  const data = summary.status === 'data' ? summary.data : null;
  const prints = data !== null && (data.enabled || data.waiting > 0);
  if (!prints && !active && summary.status !== 'error') return null;
  const waiting = data?.waiting ?? 0;
  return (
    <SidebarNavItem
      label={t('print.queue.nav')}
      icon={Printer}
      isActive={active}
      badge={waiting}
      badgeLabel={t('print.queue.navWaiting', { count: waiting })}
    >
      <Link to={path} />
    </SidebarNavItem>
  );
}
