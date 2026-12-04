import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SidebarMenuButton, SidebarMenuItem } from '@broccoli/web-sdk/ui';
import { Balloon } from 'lucide-react';
import { Link, useLocation } from 'react-router';

import { VENUES_PATH } from './lib/contest-route';

/** The runners' list of contests that use balloons, in the main sidebar. */
export function VenuesNavItem() {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const active = pathname === VENUES_PATH;
  return (
    <SidebarMenuItem>
      <SidebarMenuButton
        asChild
        isActive={active}
        tooltip={t('balloons.venues.nav')}
      >
        <Link to={VENUES_PATH}>
          <Balloon className={active ? 'text-sidebar-primary' : undefined} />
          <span>{t('balloons.venues.nav')}</span>
        </Link>
      </SidebarMenuButton>
    </SidebarMenuItem>
  );
}
