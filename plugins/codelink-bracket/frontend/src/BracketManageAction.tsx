import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, DropdownMenuItem, SidebarNavItem } from '@broccoli/web-sdk/ui';
import { CalendarDays } from 'lucide-react';
import { Link, useLocation } from 'react-router';

import { managementPath } from './lib/links';

export function BracketManageAction({
  contestId,
  contestType,
  variant = 'panel',
}: {
  contestId?: number;
  contestType?: string;
  /** `sidebar` is the contest's Staff section. */
  variant?: 'panel' | 'menu' | 'sidebar';
}) {
  const { user } = useAuth();
  const { t } = useTranslation();
  const { pathname } = useLocation();
  if (
    !contestId ||
    contestType !== 'codelink-bracket' ||
    !user?.permissions.includes(CONTEST_MANAGE)
  )
    return null;
  if (variant === 'sidebar') {
    const to = managementPath(contestId);
    return (
      <SidebarNavItem
        label={t('codelink-bracket.manage.action')}
        icon={CalendarDays}
        isActive={pathname.startsWith(to)}
      >
        <Link to={to} />
      </SidebarNavItem>
    );
  }
  const link = (
    <Link to={managementPath(contestId)}>
      <CalendarDays className="h-3.5 w-3.5" />
      {t('codelink-bracket.manage.action')}
    </Link>
  );
  return variant === 'menu' ? (
    <DropdownMenuItem asChild>{link}</DropdownMenuItem>
  ) : (
    <Button
      asChild
      variant="ghost"
      size="sm"
      className="w-full justify-start gap-2 h-8 text-xs"
    >
      {link}
    </Button>
  );
}
