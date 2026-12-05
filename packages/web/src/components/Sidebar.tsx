import { parseApiError, useApiClient } from '@broccoli/web-sdk/api';
import {
  signInPath,
  useAuth,
  useAuthReady,
  USER_PERMISSIONS,
} from '@broccoli/web-sdk/auth';
import { contestProblemTitle } from '@broccoli/web-sdk/contest';
import { type I18nContextValue, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  CONTEST_EXPORT,
  CONTEST_MANAGE,
  CONTEST_REVIEW_ACTIVITY,
  DLQ_MANAGE,
  PLUGIN_MANAGE,
  PROBLEM_CREATE,
  PROBLEM_DELETE,
  PROBLEM_EDIT,
  ROLE_MANAGE,
  SUBMISSION_VIEW_ALL,
  SYSTEM_VIEW,
  USER_MANAGE,
} from '@broccoli/web-sdk/permissions';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  Sidebar as SidebarUI,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuBadge,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarRail,
  Skeleton,
  useSidebar,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import {
  Activity,
  Archive,
  BarChart3,
  ChevronUp,
  Code2,
  Gauge,
  Home,
  Inbox,
  LayoutGrid,
  LifeBuoy,
  LogOut,
  MessageCircle,
  Presentation,
  Puzzle,
  RotateCcw,
  ShieldCheck,
  Trophy,
  User,
  Users,
} from 'lucide-react';
import { useEffect, useState } from 'react';
import { Link, useLocation } from 'react-router';

import { useUnseenNoticeCount } from '@/features/clarification/notice-store';
import { useContest } from '@/features/contest/contexts/contest-context';
import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';
import { activeAlertCount } from '@/features/ops/browser-store';
import { OPS_PATH } from '@/features/ops/components/OpsWatch';
import { ReportProblemDialog } from '@/features/ops/components/ReportProblemDialog';
import { DASHBOARD_PERMISSIONS } from '@/lib/admin-access';
import type { MessageKey } from '@/lib/i18n/catalog';

import logo from '../../resources/Logo.png';
import { LocaleSelector } from './LocaleSelector';
import { ThemeToggle } from './ThemeSwitcher';

interface MenuItem {
  key: MessageKey;
  icon: React.ComponentType<React.SVGProps<SVGSVGElement>>;
  url: string;
  exact: boolean;
  requiredPermissions?: string[];
  /** A count of new things behind the item, shown as a badge when not 0. */
  badge?: number;
  /** The badge counts alerts, not news. */
  badgeTone?: 'alert';
}

const adminMenuItems: MenuItem[] = [
  {
    key: 'sidebar.dashboard',
    icon: Home,
    url: '/admin',
    exact: true,
    requiredPermissions: [...DASHBOARD_PERMISSIONS],
  },
  {
    key: 'sidebar.users',
    icon: Users,
    url: '/admin/users',
    exact: false,
    requiredPermissions: [USER_MANAGE, ROLE_MANAGE],
  },
  {
    key: 'sidebar.problems',
    icon: Code2,
    url: '/problems',
    exact: false,
    requiredPermissions: [PROBLEM_CREATE, PROBLEM_EDIT, PROBLEM_DELETE],
  },
  {
    key: 'sidebar.contests',
    icon: Trophy,
    url: '/contests',
    exact: false,
    requiredPermissions: [CONTEST_MANAGE],
  },
  {
    key: 'sidebar.archives',
    icon: Archive,
    url: '/admin/archives',
    exact: false,
    requiredPermissions: [CONTEST_EXPORT],
  },
  {
    key: 'sidebar.plugins',
    icon: Puzzle,
    url: '/admin/plugins',
    exact: false,
    requiredPermissions: [PLUGIN_MANAGE],
  },
  {
    key: 'sidebar.allSubmissions',
    icon: Activity,
    url: '/admin/submissions',
    exact: false,
    requiredPermissions: [SUBMISSION_VIEW_ALL],
  },
  {
    key: 'sidebar.system',
    icon: Gauge,
    url: '/admin/system',
    exact: false,
    requiredPermissions: [SYSTEM_VIEW],
  },
  {
    key: 'sidebar.dlq',
    icon: Inbox,
    url: '/admin/dlq',
    exact: false,
    requiredPermissions: [DLQ_MANAGE],
  },
];

const filterByPermissions = (
  items: MenuItem[],
  permissions: string[],
): MenuItem[] => {
  return items.filter((item) => {
    if (!item.requiredPermissions) return true;
    return item.requiredPermissions.some((perm) => permissions.includes(perm));
  });
};

function MenuGroupItems({
  items,
  pathname,
  t,
}: {
  items: MenuItem[];
  pathname: string;
  t: I18nContextValue['t'];
}) {
  return (
    <>
      {items.map(({ key, icon: Icon, url, exact, badge, badgeTone }) => {
        const title = t(key);
        const active = exact ? pathname === url : pathname.startsWith(url);
        return (
          <SidebarMenuItem key={key}>
            <SidebarMenuButton asChild isActive={active} tooltip={title}>
              <Link to={url}>
                <Icon className={active ? 'text-sidebar-primary' : undefined} />
                <span>{title}</span>
              </Link>
            </SidebarMenuButton>
            {!!badge && (
              <SidebarMenuBadge
                // The base badge darkens its text on a hovered or active row,
                // which reads black on this colour, so the foreground is pinned.
                className={
                  badgeTone === 'alert'
                    ? 'bg-destructive text-destructive-foreground peer-hover/menu-button:text-destructive-foreground peer-data-[active=true]/menu-button:text-destructive-foreground'
                    : 'bg-primary-solid text-primary-solid-foreground peer-hover/menu-button:text-primary-solid-foreground peer-data-[active=true]/menu-button:text-primary-solid-foreground'
                }
                role="status"
                aria-label={
                  badgeTone === 'alert'
                    ? t('sidebar.alertCount', { count: badge })
                    : t('sidebar.newCount', { count: badge })
                }
              >
                {badge}
              </SidebarMenuBadge>
            )}
          </SidebarMenuItem>
        );
      })}
    </>
  );
}

function ContestProblemsGroup() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { contestId: ctxContestId, contestTitle } = useContest();
  const { pathname } = useLocation();
  const apiClient = useApiClient();
  const authReady = useAuthReady();

  const urlContestId = (() => {
    const m = pathname.match(/^\/contests\/(\d+)/);
    return m ? Number(m[1]) : null;
  })();

  const contestId = ctxContestId ?? urlContestId;
  const { hideLabels } = useProblemPresentation(contestId, user?.id);
  const unseenNotices = useUnseenNoticeCount(contestId);

  const { data: contestData, error: contestError } = useQuery({
    queryKey: ['contest', contestId],
    enabled: authReady && !!contestId && !contestTitle,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}', {
        params: { path: { id: contestId! } },
      });
      if (error) throw error;
      return data;
    },
  });

  const resolvedTitle = contestTitle ?? contestData?.title ?? null;

  // A problem list that could not load offers to load it again, instead of
  // reading as a contest with no problems.
  const problemsQuery = useContestProblems(contestId);
  const problems = problemsQuery.data;

  // A contest that does not exist (an old link to a deleted one) has no
  // pages to list: the page itself says so.
  if (!contestId || parseApiError(contestError)?.code === 'NOT_FOUND') {
    return <></>;
  }

  return (
    <SidebarGroup>
      <SidebarGroupLabel>
        {resolvedTitle ?? t('contests.problems')}
      </SidebarGroupLabel>
      <SidebarGroupContent>
        <SidebarMenu>
          <MenuGroupItems
            items={[
              {
                key: 'sidebar.contestshomepage',
                icon: Presentation,
                url: `/contests/${contestId}`,
                exact: true,
              },
              {
                key: 'sidebar.qa',
                icon: MessageCircle,
                url: `/contests/${contestId}/qa`,
                exact: false,
                badge: unseenNotices,
              },
              {
                key: 'sidebar.submissions',
                icon: Code2,
                url: `/contests/${contestId}/submissions`,
                exact: false,
              },
              {
                key: 'sidebar.rankings',
                icon: BarChart3,
                url: `/contests/${contestId}/rankings`,
                exact: false,
              },
              ...filterByPermissions(
                [
                  {
                    key: 'sidebar.integrity',
                    icon: ShieldCheck,
                    url: `/contests/${contestId}/integrity`,
                    exact: false,
                    requiredPermissions: [CONTEST_REVIEW_ACTIVITY],
                  },
                ],
                user?.permissions ?? [],
              ),
            ]}
            pathname={pathname}
            t={t}
          />
          {/* Contest pages a plugin adds, each a SidebarMenuItem; a slot's
              permission decides who sees it. */}
          <Slot
            name="sidebar.contest.menu"
            as={null}
            slotProps={{ contestId }}
          />
          {problemsQuery.isError && !problems && (
            <SidebarMenuItem>
              <SidebarMenuButton
                onClick={() => void problemsQuery.refetch()}
                disabled={problemsQuery.isFetching}
                tooltip={t('sidebar.problemsRetry')}
              >
                <RotateCcw />
                <span>{t('sidebar.problemsRetry')}</span>
              </SidebarMenuButton>
            </SidebarMenuItem>
          )}
          {problems?.map((p) => {
            const isActive =
              pathname === `/contests/${contestId}/problems/${p.problem_id}`;
            return (
              <SidebarMenuItem key={p.problem_id}>
                <SidebarMenuButton
                  asChild
                  isActive={isActive}
                  tooltip={
                    hideLabels
                      ? contestProblemTitle(p, t)
                      : `${p.label}. ${contestProblemTitle(p, t)}`
                  }
                >
                  <Link to={`/contests/${contestId}/problems/${p.problem_id}`}>
                    {!hideLabels && (
                      <span className="relative flex size-4 shrink-0 items-center justify-center">
                        <span
                          className={`absolute flex size-5 items-center justify-center rounded text-[11px] font-bold leading-none ${
                            isActive
                              ? 'bg-sidebar-primary text-sidebar-primary-foreground'
                              : 'bg-sidebar-foreground/10 text-sidebar-foreground/60'
                          }`}
                        >
                          {p.label}
                        </span>
                      </span>
                    )}
                    <span>{contestProblemTitle(p, t)}</span>
                  </Link>
                </SidebarMenuButton>
              </SidebarMenuItem>
            );
          })}
        </SidebarMenu>
      </SidebarGroupContent>
    </SidebarGroup>
  );
}

function PlatformGroup() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { pathname } = useLocation();
  const apiClient = useApiClient();
  const permissions = user?.permissions || [];
  const opsAlerts = activeAlertCount.use();
  const adminItems = filterByPermissions(adminMenuItems, permissions).map(
    (item) =>
      item.url === OPS_PATH
        ? { ...item, badge: opsAlerts, badgeTone: 'alert' as const }
        : item,
  );

  // How many contests the user may enter: one row and the total answer it.
  const contestCount = useQuery({
    queryKey: ['dashboard-contests', 'count'],
    enabled: !!user,
    staleTime: 5 * 60 * 1000,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests', {
        params: { query: { page: 1, per_page: 1 } },
      });
      if (error) throw error;
      return data.pagination.total;
    },
  });

  // A contest list that could not load still offers the contest selector,
  // which says why.
  const multipleContests = contestCount.isError || (contestCount.data ?? 0) > 1;
  const havePermissions = user
    ? USER_PERMISSIONS.some((perm) => user.permissions.includes(perm))
    : false;

  return (
    <SidebarGroup>
      {(multipleContests || havePermissions) && (
        <SidebarGroupLabel>
          {havePermissions ? t('sidebar.admin') : t('sidebar.platform')}
        </SidebarGroupLabel>
      )}
      <SidebarGroupContent>
        <SidebarMenu>
          {multipleContests && !havePermissions && (
            <SidebarMenuItem key="sidebar.selector">
              <SidebarMenuButton asChild isActive={pathname === '/'}>
                <Link to="/">
                  <LayoutGrid
                    className={
                      pathname === '/' ? 'text-sidebar-primary' : undefined
                    }
                  />
                  <span>{t('sidebar.selector')}</span>
                </Link>
              </SidebarMenuButton>
            </SidebarMenuItem>
          )}
          <MenuGroupItems items={adminItems} pathname={pathname} t={t} />
          <Slot name="sidebar.platform.menu" as={null} />
        </SidebarMenu>
      </SidebarGroupContent>
    </SidebarGroup>
  );
}

export function Sidebar() {
  const { t } = useTranslation();
  const { user, logout, isLoading, unreachable } = useAuth();
  // Nobody is known while the session is restored, or cannot be.
  const viewerUnknown = isLoading || unreachable;
  const { pathname, search } = useLocation();
  const { setOpenMobile } = useSidebar();
  const [reportOpen, setReportOpen] = useState(false);

  // On a phone the sidebar is a sheet over the page: a link followed from it
  // closes it, or it would cover the page it opened.
  useEffect(() => {
    setOpenMobile(false);
  }, [pathname, setOpenMobile]);

  return (
    <SidebarUI collapsible="icon">
      <SidebarHeader>
        <SidebarMenu>
          <SidebarMenuItem>
            <SidebarMenuButton size="lg" asChild className="h-auto p-0">
              <Link to="/">
                <img
                  src={logo}
                  alt={t('app.name')}
                  className="flex items-center justify-center w-full"
                />
              </Link>
            </SidebarMenuButton>
          </SidebarMenuItem>
          <Slot name="sidebar.header" as={null} />
        </SidebarMenu>
      </SidebarHeader>

      <SidebarContent>
        <Slot name="sidebar.content.before" as="div" />
        <PlatformGroup />

        <ContestProblemsGroup />

        <Slot name="sidebar.groups" as="div" />

        <Slot name="sidebar.content.after" as="div" />
      </SidebarContent>

      <SidebarFooter>
        <SidebarMenu>
          <Slot name="sidebar.footer" as={null} />
          <LocaleSelector />
          <ThemeToggle />
          <SidebarMenuItem>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <SidebarMenuButton>
                  <User className="h-4 w-4" />
                  {/* Neither the user nor a guest. */}
                  {viewerUnknown ? (
                    <Skeleton
                      className="h-4 flex-1"
                      aria-label={t('common.loading')}
                    />
                  ) : (
                    <span className="flex-1">
                      {user ? user.display_name : t('sidebar.guest')}
                    </span>
                  )}
                  <ChevronUp className="ml-auto h-4 w-4" />
                </SidebarMenuButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent
                side="top"
                className="w-(--radix-dropdown-menu-trigger-width)"
              >
                {user ? (
                  <>
                    <DropdownMenuItem onSelect={() => setReportOpen(true)}>
                      <LifeBuoy className="mr-2 h-4 w-4" />
                      {t('report.menu')}
                    </DropdownMenuItem>
                    <Link to="/">
                      <DropdownMenuItem onClick={logout}>
                        <LogOut className="mr-2 h-4 w-4" />
                        {t('auth.logout')}
                      </DropdownMenuItem>
                    </Link>
                  </>
                ) : (
                  <DropdownMenuItem asChild>
                    <Link to={signInPath(`${pathname}${search}`)}>
                      {t('nav.signIn')}
                    </Link>
                  </DropdownMenuItem>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          </SidebarMenuItem>
        </SidebarMenu>
      </SidebarFooter>
      <SidebarRail />
      {user && (
        <ReportProblemDialog open={reportOpen} onOpenChange={setReportOpen} />
      )}
    </SidebarUI>
  );
}
import { useProblemPresentation } from '@broccoli/web-sdk/problem';
