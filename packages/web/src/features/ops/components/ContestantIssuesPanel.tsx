import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SITE_CHANNEL, useLiveQuery } from '@broccoli/web-sdk/live';
import {
  SUBMISSION_REJUDGE,
  SUBMISSION_VIEW_ALL,
} from '@broccoli/web-sdk/permissions';
import { getStatusLabel, isTerminalStatus } from '@broccoli/web-sdk/submission';
import {
  Button,
  EmptyState,
  FilterBar,
  Label,
  PaginatedList,
  QueryView,
  Switch,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  Bug,
  CheckCircle2,
  ChevronDown,
  CloudOff,
  History,
  ImageIcon,
  type LucideIcon,
  MessageSquareWarning,
  ServerCrash,
} from 'lucide-react';
import { useEffect, useState } from 'react';
import { Link } from 'react-router';
import { toast } from 'sonner';

import { systemOverviewKey } from '@/features/system/hooks/useSystemOverview';
import type {
  ClientIssueEntry,
  ClientIssueKind,
} from '@/features/system/types';

import { queueHref } from '../ops-links';
import {
  LIVE_LIST,
  PAGE_SIZE,
  useFilteredPage,
  usePageInRange,
} from '../paging';
import { useDebounced } from '../use-debounced';
import { useDuration } from '../use-duration';
import {
  Chip,
  DEFAULT_WINDOW,
  SearchBox,
  type Window,
  WindowSelect,
} from './OpsFilters';
import { StepList } from './StepList';

const KINDS: readonly ClientIssueKind[] = [
  'report',
  'connection_lost',
  'request_failed',
  'crash',
  'outdated',
];

const KIND_ICON: Record<ClientIssueKind, LucideIcon> = {
  report: MessageSquareWarning,
  connection_lost: CloudOff,
  request_failed: ServerCrash,
  crash: Bug,
  outdated: History,
};

const KIND_LABEL = {
  report: 'ops.issues.kind.report',
  connection_lost: 'ops.issues.kind.connection_lost',
  request_failed: 'ops.issues.kind.request_failed',
  crash: 'ops.issues.kind.crash',
  outdated: 'ops.issues.kind.outdated',
} as const;

const clientIssuesKey = ['ops', 'client-issues'] as const;
const ISSUES_POLL_MS = 10_000;

/**
 * What contestants' browsers ran into and what they reported, so an admin
 * called to a classroom can look the contestant up by name before walking
 * over: one contestant's trouble, or many at once (the network, the server).
 */
export function ContestantIssuesPanel() {
  const { t } = useTranslation();
  const [search, setSearch] = useState('');
  const [kind, setKind] = useState<ClientIssueKind | null>(null);
  const [openOnly, setOpenOnly] = useState(false);
  const [since, setSince] = useState<Window>(DEFAULT_WINDOW);
  const q = useDebounced(search.trim());

  const [page, setPage] = useFilteredPage(
    JSON.stringify([q, openOnly, since, kind]),
  );
  const query = useClientIssues({ q, openOnly, since, kind, page });
  const loaded = loadedData(useQueryState(query));
  usePageInRange(page, loaded?.pagination.total_pages, setPage);
  // The chips count contestants, not events: ten crashes on one machine are
  // one contestant's problem. The server counts every kind, whichever is
  // picked.
  const users = new Map(loaded?.kinds.map((k) => [k.kind, k.users]));

  return (
    <div className="space-y-3">
      <FilterBar
        search={<SearchBox value={search} onChange={setSearch} />}
        active={since !== DEFAULT_WINDOW || openOnly || kind !== null}
        onClear={() => {
          setSince(DEFAULT_WINDOW);
          setOpenOnly(false);
          setKind(null);
        }}
      >
        <WindowSelect value={since} onChange={setSince} />
        <div className="flex h-8 items-center gap-2 text-sm">
          <Switch
            id="ops-issues-open"
            checked={openOnly}
            onCheckedChange={setOpenOnly}
          />
          <Label htmlFor="ops-issues-open">{t('ops.issues.openOnly')}</Label>
        </div>
      </FilterBar>
      <div className="flex flex-wrap gap-2">
        <Chip
          pressed={kind === null}
          onClick={() => setKind(null)}
          label={t('ops.issues.allKinds')}
        />
        {KINDS.map((k) => (
          <Chip
            key={k}
            pressed={kind === k}
            onClick={() => setKind(kind === k ? null : k)}
            label={t(KIND_LABEL[k])}
            figure={String(users.get(k) ?? 0)}
          />
        ))}
      </div>

      <QueryView
        query={query}
        isEmpty={(data) => data.pagination.total === 0}
        empty={
          <EmptyState
            icon={
              <CheckCircle2 className="h-6 w-6 text-emerald-600" aria-hidden />
            }
          >
            {t('ops.issues.empty')}
          </EmptyState>
        }
      >
        {(data) => (
          <PaginatedList
            items={data.issues}
            pagination={data.pagination}
            onPageChange={setPage}
            loading={query.isFetching}
          >
            {(issues) => (
              <ul className="divide-y rounded-lg border bg-card">
                {issues.map((issue) => (
                  <IssueRow key={issue.id} issue={issue} />
                ))}
              </ul>
            )}
          </PaginatedList>
        )}
      </QueryView>
    </div>
  );
}

function useClientIssues(filter: {
  q: string;
  openOnly: boolean;
  since: Window;
  kind: ClientIssueKind | null;
  page: number;
}) {
  const apiClient = useApiClient();
  const { q, openOnly, since, kind, page } = filter;
  return useLiveQuery({
    queryKey: [...clientIssuesKey, { q, openOnly, since, kind, page }],
    pace: ISSUES_POLL_MS,
    // Told to `system:view` holders as each report arrives and each is
    // resolved: every page reads again, no more often than it polled.
    live: {
      channel: SITE_CHANNEL,
      topics: 'ops.issues',
      invalidates: clientIssuesKey,
      minIntervalMs: ISSUES_POLL_MS,
    },
    ...LIVE_LIST,
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/admin/system/client-issues',
        {
          params: {
            query: {
              q: q || undefined,
              open_only: openOnly || undefined,
              since_minutes: since,
              kind: kind ?? undefined,
              page,
              per_page: PAGE_SIZE,
            },
          },
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

/** The picture of the page the user attached, loaded once its details
 * open, and opened full size in a new tab. */
function IssueScreenshot({ issueId }: { issueId: number }) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const query = useQuery({
    queryKey: ['ops', 'client-issue-screenshot', issueId],
    // The picture never changes; it is read once per page.
    staleTime: Infinity,
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/admin/system/client-issues/{id}/screenshot',
        { params: { path: { id: issueId } }, parseAs: 'blob' },
      );
      if (error) throw error;
      return data as Blob;
    },
  });
  const state = useQueryState(query);
  const blob = loadedData(state);
  const [url, setUrl] = useState<string>();
  useEffect(() => {
    if (!blob) return;
    const next = URL.createObjectURL(blob);
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [blob]);
  return (
    <div>
      <p className="flex items-center gap-1.5 font-medium text-muted-foreground">
        <ImageIcon className="h-3.5 w-3.5" aria-hidden />
        {t('ops.issues.detail.screenshot')}
      </p>
      {state.status === 'error' ? (
        <p className="mt-1 text-destructive">
          {t('ops.issues.detail.screenshotFailed')}
        </p>
      ) : url ? (
        <a
          href={url}
          target="_blank"
          rel="noreferrer"
          className="mt-1 block w-fit"
          aria-label={t('ops.issues.detail.screenshotOpen')}
        >
          <img
            src={url}
            alt={t('ops.issues.detail.screenshot')}
            className="max-h-72 max-w-full rounded-md border bg-background object-contain"
          />
        </a>
      ) : (
        <div className="mt-1 h-40 w-64 max-w-full animate-pulse rounded-md border bg-muted" />
      )}
    </div>
  );
}

function IssueRow({ issue }: { issue: ClientIssueEntry }) {
  const { t } = useTranslation();
  const duration = useDuration();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const errorMessage = useErrorMessage();
  const { user } = useAuth();
  const canResolve = !!user?.permissions.includes(SUBMISSION_REJUDGE);
  const canSeeSubmissions = !!user?.permissions.includes(SUBMISSION_VIEW_ALL);
  const [open, setOpen] = useState(false);
  const [resolving, setResolving] = useState(false);
  const Icon = KIND_ICON[issue.kind];
  const resolved = issue.resolved_at != null;
  const { detail } = issue;

  const what = (() => {
    switch (issue.kind) {
      case 'request_failed':
        return t('ops.issues.requestFailed', {
          request: detail.request ?? issue.summary,
          status: detail.status ?? t('ops.issues.noAnswer'),
        });
      case 'connection_lost':
        return t('ops.issues.offlineFor', {
          duration: duration(detail.offline_secs ?? 0),
        });
      case 'outdated':
        return t('ops.issues.outdatedSummary');
      case 'crash':
      case 'report':
        return issue.summary;
    }
  })();

  async function resolve() {
    setResolving(true);
    try {
      const { error } = await apiClient.POST(
        '/admin/system/client-issues/{id}/resolve',
        { params: { path: { id: issue.id } } },
      );
      if (error) {
        toast.error(errorMessage(error, t('ops.issues.resolveFailed')));
        return;
      }
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: clientIssuesKey }),
        queryClient.invalidateQueries({ queryKey: systemOverviewKey }),
      ]);
    } finally {
      setResolving(false);
    }
  }

  type Fact = { label: string; value: React.ReactNode };
  const facts = (
    [
      detail.page && { label: t('ops.issues.detail.page'), value: detail.page },
      detail.request &&
        issue.kind !== 'request_failed' && {
          label: t('ops.issues.detail.request'),
          value: detail.request,
        },
      canSeeSubmissions && {
        label: t('ops.issues.detail.lastSubmission'),
        value: issue.last_submission ? (
          <span className="inline-flex flex-wrap gap-x-2">
            <Link
              to={`/submissions/${issue.last_submission.id}`}
              className="underline underline-offset-2"
            >
              {t('ops.issues.detail.lastSubmissionValue', {
                id: issue.last_submission.id,
                status: getStatusLabel(issue.last_submission.status, t),
              })}
            </Link>
            {!isTerminalStatus(issue.last_submission.status) && (
              <Link
                to={queueHref({
                  q: `#${issue.last_submission.id}`,
                  phase:
                    issue.last_submission.status === 'Queued'
                      ? 'waiting'
                      : 'running',
                })}
                className="text-primary underline underline-offset-2"
              >
                {t('ops.issues.detail.findInQueue')}
              </Link>
            )}
          </span>
        ) : (
          t('ops.issues.detail.none')
        ),
      },
      {
        label: t('ops.issues.detail.firstSeen'),
        value: <Timestamp value={issue.first_at} format="dateTime" />,
      },
      detail.user_agent && {
        label: t('ops.issues.detail.browser'),
        value: detail.user_agent,
      },
      issue.client_addr && {
        label: t('ops.issues.detail.address'),
        value: issue.client_addr,
      },
    ] as (Fact | false | '' | null | undefined)[]
  ).filter((f): f is Fact => !!f);

  return (
    <li className={`px-4 py-3 ${resolved ? 'opacity-60' : ''}`}>
      <div className="flex flex-wrap items-start gap-x-3 gap-y-2">
        <Icon
          className={`mt-0.5 h-5 w-5 shrink-0 ${
            issue.kind === 'report' && !resolved
              ? 'text-amber-600 dark:text-amber-400'
              : 'text-muted-foreground'
          }`}
          aria-label={t(KIND_LABEL[issue.kind])}
        />
        <div className="min-w-0 flex-1">
          <p className="flex flex-wrap items-baseline gap-x-2">
            <span className="font-medium">{issue.user.display_name}</span>
            <span className="text-xs text-muted-foreground">
              @{issue.user.username}
            </span>
          </p>
          <p
            className={`mt-0.5 text-sm break-words ${
              issue.kind === 'report' ? 'whitespace-pre-wrap' : ''
            }`}
          >
            {what}
          </p>
          <p className="mt-0.5 text-xs text-muted-foreground">
            {t(KIND_LABEL[issue.kind])}
            {' · '}
            {t('ops.issues.occurrences', { count: issue.occurrences })}
            {' · '}
            <Timestamp value={issue.last_at} format="relative" />
            {issue.contest_title && ` · ${issue.contest_title}`}
            {resolved &&
              ` · ${t('ops.issues.resolved', { who: issue.resolved_by ?? t('ops.hold.banner.someone') })}`}
          </p>
        </div>
        <div className="flex w-full shrink-0 items-center gap-2 pl-8 sm:w-auto sm:pl-0">
          {!resolved && canResolve && (
            <Button
              variant="outline"
              size="sm"
              aria-label={t('ops.issues.resolveFor', {
                name: issue.user.display_name,
              })}
              disabled={resolving}
              onClick={() => void resolve()}
            >
              <CheckCircle2 className="mr-1 h-3.5 w-3.5" aria-hidden />
              {t('ops.issues.resolve')}
            </Button>
          )}
          <Button
            variant="ghost"
            size="sm"
            aria-expanded={open}
            aria-label={t('ops.issues.detailsFor', {
              name: issue.user.display_name,
            })}
            onClick={() => setOpen(!open)}
          >
            {open ? t('ops.issues.hideDetails') : t('ops.issues.showDetails')}
            <ChevronDown
              className={`ml-1 h-3.5 w-3.5 transition-transform ${open ? 'rotate-180' : ''}`}
              aria-hidden
            />
          </Button>
        </div>
      </div>
      {open && (
        <div className="mt-3 space-y-3 rounded-md bg-muted/50 p-3 text-xs sm:ml-8">
          <dl className="grid gap-x-4 gap-y-1.5 sm:grid-cols-[max-content_1fr]">
            {facts.map((f) => (
              <div key={f.label} className="contents">
                <dt className="text-muted-foreground">{f.label}</dt>
                <dd className="min-w-0 break-words">{f.value}</dd>
              </div>
            ))}
          </dl>
          {detail.steps && detail.steps.length > 0 && (
            <div>
              <p className="font-medium text-muted-foreground">
                {t('ops.issues.detail.steps')}
              </p>
              <StepList steps={detail.steps} className="mt-1" />
            </div>
          )}
          {issue.has_screenshot && <IssueScreenshot issueId={issue.id} />}
          {detail.stack && (
            <div>
              <p className="font-medium text-muted-foreground">
                {t('ops.issues.detail.stack')}
              </p>
              <pre className="mt-1 max-h-48 overflow-auto whitespace-pre-wrap break-all font-mono text-2xs">
                {detail.stack}
              </pre>
            </div>
          )}
        </div>
      )}
    </li>
  );
}
