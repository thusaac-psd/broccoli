import { useAuth } from '@broccoli/web-sdk/auth';
import { pollInterval, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  SidebarMenuBadge,
  SidebarMenuButton,
  SidebarMenuItem,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { Balloon } from 'lucide-react';
import { Link, useLocation } from 'react-router';

import { balloonKeys, useBalloonsApi } from './lib/api';
import { balloonsPath } from './lib/contest-route';

/** How often the sidebar counts waiting balloons. */
const SUMMARY_POLL_MS = 15_000;

interface Props {
  contestId?: number;
}

/**
 * The contest's Balloons page in its sidebar, with how many balloons wait.
 * Runners see it only where the contest uses balloons; organizers always do,
 * since that page is where they turn balloons on. The page itself needs
 * `contest:assist` too, which the seeded admin role has; a custom organizer
 * role needs both.
 */
export function BalloonsNavItem({ contestId }: Props) {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const { user } = useAuth();
  const isManager = user?.permissions?.includes(CONTEST_MANAGE) ?? false;
  const api = useBalloonsApi(contestId ?? 0);
  const summary = useQuery({
    queryKey: balloonKeys.summary(contestId ?? 0),
    queryFn: () => api.summary(),
    enabled: contestId !== undefined,
    refetchInterval: pollInterval(SUMMARY_POLL_MS),
  });

  // A summary that failed to load hides the badge, never the organizer's way
  // in; a runner sees the page once the summary says the contest uses it.
  const state = useQueryState(summary);
  const data = state.status === 'data' ? state.data : null;

  if (contestId === undefined) return null;
  const enabled = data !== null && data.enabled;
  if (!enabled && !isManager) return null;

  const path = balloonsPath(contestId);
  const active = pathname === path;
  const waiting = data === null ? 0 : data.waiting;
  return (
    <SidebarMenuItem>
      <SidebarMenuButton asChild isActive={active} tooltip={t('balloons.nav')}>
        <Link to={path}>
          <Balloon className={active ? 'text-sidebar-primary' : undefined} />
          <span>{t('balloons.nav')}</span>
        </Link>
      </SidebarMenuButton>
      {enabled && waiting > 0 && (
        <SidebarMenuBadge
          aria-label={t('balloons.navWaiting', { count: waiting })}
        >
          {waiting}
        </SidebarMenuBadge>
      )}
    </SidebarMenuItem>
  );
}
