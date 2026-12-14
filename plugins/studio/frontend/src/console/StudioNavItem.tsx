import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SidebarNavItem } from '@broccoli/web-sdk/ui';
import { Clapperboard } from 'lucide-react';
import { Link, useLocation } from 'react-router';

/** The director console in the contest's sidebar, for its organizers. */
export function StudioNavItem({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  if (contestId === undefined) return null;
  const path = `/contests/${contestId}/studio`;
  return (
    <SidebarNavItem
      label={t('studio.console.nav')}
      icon={Clapperboard}
      isActive={pathname === path}
    >
      <Link to={path} />
    </SidebarNavItem>
  );
}
