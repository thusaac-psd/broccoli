import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, DropdownMenuItem, SidebarNavItem } from '@broccoli/web-sdk/ui';
import { ScanSearch } from 'lucide-react';
import { Link, useLocation } from 'react-router';

import { similarityPath } from './lib/links';

/** "Similarity check" in a contest's admin actions and its row menu. */
export function SimilarityAction({
  contestId,
  variant = 'panel',
}: {
  contestId?: number;
  /** `sidebar` is the contest's Staff section. */
  variant?: 'panel' | 'menu' | 'sidebar';
}) {
  const { user } = useAuth();
  const { t } = useTranslation();
  const { pathname } = useLocation();
  if (!contestId || !user?.permissions.includes(CONTEST_MANAGE)) return null;
  if (variant === 'sidebar') {
    const to = similarityPath(contestId);
    return (
      <SidebarNavItem
        label={t('dolos.action')}
        icon={ScanSearch}
        isActive={pathname.startsWith(to)}
      >
        <Link to={to} />
      </SidebarNavItem>
    );
  }
  const link = (
    <Link to={similarityPath(contestId)}>
      <ScanSearch className="h-3.5 w-3.5" />
      {t('dolos.action')}
    </Link>
  );
  return variant === 'menu' ? (
    <DropdownMenuItem asChild>{link}</DropdownMenuItem>
  ) : (
    <Button
      asChild
      variant="ghost"
      size="sm"
      className="h-8 w-full justify-start gap-2 text-xs"
    >
      {link}
    </Button>
  );
}
