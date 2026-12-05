import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SidebarNavItem } from '@broccoli/web-sdk/ui';
import { Printer } from 'lucide-react';
import { Link, useLocation } from 'react-router';

import { printQueuePath } from './lib/links';

/**
 * The contest's print queue in its sidebar's Staff section. The slot's
 * `contest:assist` permission shows it to the people working the venue.
 */
export function PrintNavItem({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  if (contestId === undefined) return null;
  const path = printQueuePath(contestId);
  return (
    <SidebarNavItem
      label={t('print.queue.nav')}
      icon={Printer}
      isActive={pathname === path}
    >
      <Link to={path} />
    </SidebarNavItem>
  );
}
