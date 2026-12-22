import { useApiClient } from '@broccoli/web-sdk/api';
import {
  signInPath,
  useAuth,
  useAuthReady,
  USER_PERMISSIONS,
} from '@broccoli/web-sdk/auth';
import { contestProblemTitle } from '@broccoli/web-sdk/contest';
import { type I18nContextValue, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  CONTEST_ASSIST,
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
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarNavItem,
  SidebarRail,
  Skeleton,
  useSidebar,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import {
  Activity,
  Archive,
  BarChart3,
  ChevronUp,
  ClipboardList,
  Code2,
  Flag,
  Gauge,
  Home,
  Inbox,
  LayoutGrid,
  LifeBuoy,
  LogOut,
  MessageCircle,
  Puzzle,
  RotateCcw,
  Search,
  Settings,
  ShieldCheck,
  Trophy,
  User,
  Users,
} from 'lucide-react';
import { useEffect, useState } from 'react';
import { Link, useLocation } from 'react-router';

import { useUnseenNoticeCount } from '@/features/clarification/notice-store';
import { ContestSlotProvider } from '@/features/contest/components/ContestSlotProvider';
import { ProblemProgressMark } from '@/features/contest/components/ProblemProgressMark';
import { useContest } from '@/features/contest/contexts/contest-context';
import { useContestMissing } from '@/features/contest/hooks/use-contest-info';
import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';
import { useContestProgress } from '@/features/contest/hooks/use-contest-progress';
import { useCurrentContestId } from '@/features/contest/hooks/use-current-contest-id';
import { contestSettingsPath } from '@/features/contest/utils/manage-link';
import { activeAlertCount } from '@/features/ops/browser-store';
import { OPS_PATH } from '@/features/ops/components/OpsWatch';
import { ReportProblemDialog } from '@/features/ops/components/ReportProblemDialog';
import { SEARCH_KEYS } from '@/features/search/shortcut';
import { DASHBOARD_PERMISSIONS } from '@/lib/admin-access';
import type { MessageKey } from '@/lib/i18n/catalog';

import { LocaleSelector } from './LocaleSelector';
import { Logo } from './Logo';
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
  badgeTone?: 'news' | 'alert';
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
      {items.map(({ key, icon, url, exact, badge, badgeTone }) => (
        <SidebarNavItem
          key={key}
          label={t(key)}
          icon={icon}
          isActive={exact ? pathname === url : pathname.startsWith(url)}
          badge={badge}
          badgeTone={badgeTone}
        >
          <Link to={url} />
        </SidebarNavItem>
      ))}
    </>
  );
}

function ContestProblemsGroup() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { contestId: ctxContestId, contestTitle } = useContest();
  const contestId = useCurrentContestId();
  const { pathname } = useLocation();
  const apiClient = useApiClient();
  const authReady = useAuthReady();

  const ctxTitle = contestId === ctxContestId ? contestTitle : null;
  const { hideLabels } = useProblemPresentation(contestId, user?.id);
  const unseenNotices = useUnseenNoticeCount(contestId);

  const { data: contestData } = useQuery({
    queryKey: ['contest', contestId],
    enabled: authReady && !!contestId,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}', {
        params: { path: { id: contestId! } },
      });
      if (error) throw error;
      return data;
    },
  });

  const contestMissing = useContestMissing(contestId ?? Number.NaN);
  const resolvedTitle = ctxTitle ?? contestData?.title ?? null;

  // A problem list that could not load offers to load it again, instead of
  // reading as a contest with no problems.
  const problemsQuery = useContestProblems(contestId);
  const problems = problemsQuery.data;
  const progress = useContestProgress(contestId);

  if (!contestId) return <></>;
  // A contest that does not exist (an old link to a deleted one) has no
  // pages to list: the page itself says so. Its staff links stay, since a
  // runner reads a contest only while it is active and is answered
  // not-found outside that window, yet may still work its staff pages.
  if (contestMissing) {
    return <ContestStaffGroup contestId={contestId} />;
  }

  // Under the staff pages for whoever has them: a full problem set would
  // push those below the fold.
  const isStaff = isContestStaff(user?.permissions);
  const problemItems = (
    <>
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
        const mark = progress?.get(p.problem_id);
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
                      className={`absolute flex size-5 items-center justify-center rounded text-2xs font-bold leading-none ${
                        isActive
                          ? 'bg-sidebar-primary text-sidebar-primary-foreground'
                          : 'bg-sidebar-foreground/10 text-sidebar-foreground/60'
                      }`}
                    >
                      {p.label}
                    </span>
                  </span>
                )}
                <span className="min-w-0 flex-1 truncate">
                  {contestProblemTitle(p, t)}
                </span>
                {mark && <ProblemProgressMark progress={mark} iconOnly />}
              </Link>
            </SidebarMenuButton>
          </SidebarMenuItem>
        );
      })}
    </>
  );

  return (
    <>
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
                  icon: Flag,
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
              ]}
              pathname={pathname}
              t={t}
            />
            {/* Contestant pages a plugin adds; staff pages go in the Staff
              section's slot. */}
            <Slot
              name="sidebar.contest.menu"
              as={null}
              slotProps={{ contestId }}
            />
            {!isStaff && problemItems}
          </SidebarMenu>
        </SidebarGroupContent>
      </SidebarGroup>
      <ContestStaffGroup contestId={contestId} />
      {isStaff && (
        <SidebarGroup>
          <SidebarGroupLabel>{t('contests.problems')}</SidebarGroupLabel>
          <SidebarGroupContent>
            <SidebarMenu>{problemItems}</SidebarMenu>
          </SidebarGroupContent>
        </SidebarGroup>
      )}
    </>
  );
}

/** Whoever holds one of these sees a contest's Staff section. */
const CONTEST_STAFF_PERMISSIONS = [
  CONTEST_MANAGE,
  CONTEST_ASSIST,
  CONTEST_REVIEW_ACTIVITY,
];

const isContestStaff = (permissions: string[] | undefined) =>
  CONTEST_STAFF_PERMISSIONS.some((p) => permissions?.includes(p));

/**
 * The pages for the people running a contest, under its contestant pages:
 * the host's own and every page a plugin adds through the
 * `sidebar.contest.staff` slot, each shown to whoever its permission names.
 */
function ContestStaffGroup({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { pathname } = useLocation();
  const permissions = user?.permissions ?? [];
  if (!isContestStaff(permissions)) {
    return null;
  }
  return (
    <SidebarGroup>
      <SidebarGroupLabel>{t('sidebar.staff')}</SidebarGroupLabel>
      <SidebarGroupContent>
        <SidebarMenu>
          <MenuGroupItems
            items={filterByPermissions(
              [
                {
                  key: 'sidebar.integrity',
                  icon: ShieldCheck,
                  url: `/contests/${contestId}/integrity`,
                  exact: false,
                  requiredPermissions: [CONTEST_REVIEW_ACTIVITY],
                },
                {
                  key: 'sidebar.report',
                  icon: ClipboardList,
                  url: `/contests/${contestId}/report`,
                  exact: true,
                  requiredPermissions: [CONTEST_MANAGE],
                },
              ],
              permissions,
            )}
            pathname={pathname}
            t={t}
          />
          {/* The contest's type picks which plugins' pages apply. */}
          <ContestSlotProvider contestId={contestId}>
            <Slot
              name="sidebar.contest.staff"
              as={null}
              slotProps={{ contestId, variant: 'sidebar' }}
            />
          </ContestSlotProvider>
          {permissions.includes(CONTEST_MANAGE) && (
            <SidebarNavItem
              label={t('sidebar.contestSettings')}
              icon={Settings}
              isActive={false}
            >
              <Link to={contestSettingsPath(contestId)} />
            </SidebarNavItem>
          )}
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

/**
 * Help for a contestant in a contest: the dialog takes a technical problem
 * and points a question about a problem to Q&A. It sits at the foot of the
 * sidebar with the other controls, away from the contest's pages, so a
 * contestant switching between those pages does not open it by mistake.
 */
function HelpItem({ onHelp }: { onHelp: () => void }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const inContest = useCurrentContestId() !== null;
  if (!user || user.permissions.includes(CONTEST_MANAGE) || !inContest) {
    return null;
  }
  return (
    <SidebarMenuItem>
      <SidebarMenuButton onClick={onHelp} tooltip={t('sidebar.help')}>
        <LifeBuoy />
        <span>{t('sidebar.help')}</span>
      </SidebarMenuButton>
    </SidebarMenuItem>
  );
}

/**
 * Every page the sidebar would list for the viewer. Under a
 * `NavPagesContext` its items name their pages instead of drawing them.
 */
export function SidebarPages() {
  return (
    <>
      <ContestProblemsGroup />
      <PlatformGroup />
      <Slot name="sidebar.groups" as={null} />
    </>
  );
}

export function Sidebar({ onSearch }: { onSearch?: () => void }) {
  const { t } = useTranslation();
  const { user, logout, isLoading, unreachable } = useAuth();
  // Nobody is known while the session is restored, or cannot be.
  const viewerUnknown = isLoading || unreachable;
  const { pathname, search } = useLocation();
  const { setOpenMobile } = useSidebar();
  const contestFirst =
    /^\/contests\/\d+/.test(pathname) && isContestStaff(user?.permissions);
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
            <WithTooltip content={t('app.name')} side="right">
              <SidebarMenuButton size="lg" asChild>
                <Link to="/" aria-label={t('app.name')}>
                  <Logo wordmarkClassName="group-data-[collapsible=icon]:hidden" />
                </Link>
              </SidebarMenuButton>
            </WithTooltip>
          </SidebarMenuItem>
          {onSearch && (
            <SidebarMenuItem>
              <SidebarMenuButton
                variant="outline"
                onClick={() => {
                  setOpenMobile(false);
                  onSearch();
                }}
                aria-keyshortcuts="Control+K Meta+K"
                tooltip={`${t('search.open')} (${SEARCH_KEYS})`}
              >
                <Search />
                <span className="flex-1">
                  {t('search.open')}
                </span>
                <kbd className="font-sans text-xs text-muted-foreground max-md:hidden">
                  {SEARCH_KEYS}
                </kbd>
              </SidebarMenuButton>
            </SidebarMenuItem>
          )}
          <Slot name="sidebar.header" as={null} />
        </SidebarMenu>
      </SidebarHeader>

      <SidebarContent>
        <Slot name="sidebar.content.before" as="div" />
        {/* Staff working in a contest get its pages first: under the whole
            admin menu they start below a laptop's fold. */}
        {contestFirst ? (
          <>
            <ContestProblemsGroup />
            <PlatformGroup />
          </>
        ) : (
          <>
            <PlatformGroup />
            <ContestProblemsGroup />
          </>
        )}

        <Slot name="sidebar.groups" as="div" />

        <Slot name="sidebar.content.after" as="div" />
      </SidebarContent>

      <SidebarFooter>
        <SidebarMenu>
          <Slot name="sidebar.footer" as={null} />
          <HelpItem onHelp={() => setReportOpen(true)} />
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
