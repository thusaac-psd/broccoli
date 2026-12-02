import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, DropdownMenuItem } from '@broccoli/web-sdk/ui';
import { Link } from 'react-router';

import { useIcpcContestInfo } from '../hooks/useIcpcContestInfo';
import { presentationPath } from './links';

/**
 * The organizer's way to the results presentation, among the contest's
 * admin actions: only on a contest with a scoreboard freeze, the only kind
 * with results left to reveal.
 */
export function ResultsPresentationAction({
  contestId,
  variant = 'panel',
}: {
  contestId?: number;
  variant?: 'panel' | 'menu';
}) {
  const { user } = useAuth();
  const { t } = useTranslation();
  const canManage = user?.permissions.includes(CONTEST_MANAGE) ?? false;
  const info = useIcpcContestInfo(canManage ? contestId : undefined);
  if (!contestId || !canManage || !info.data?.freeze_minutes) return null;
  const link = (
    <Link to={presentationPath(contestId)}>
      <svg
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        className="h-3.5 w-3.5"
        aria-hidden="true"
      >
        <path d="M2 3h20M21 3v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V3M7 21l5-5 5 5" />
      </svg>
      {t('icpc.results.action')}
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
