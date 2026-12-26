import { serverNow, useErrorMessage } from '@broccoli/web-sdk/api';
import { DisqualifyButton } from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { type IntegrityTimelineLinks, Slot } from '@broccoli/web-sdk/slot';
import {
  Badge,
  Button,
  Popover,
  PopoverContent,
  PopoverTrigger,
  QueryView,
  ShowMoreList,
  Skeleton,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn, downloadCsv } from '@broccoli/web-sdk/utils';
import { Download, GitCompareArrows, Loader2, X } from 'lucide-react';
import { type ReactNode, useCallback, useRef, useState } from 'react';
import { Link, Navigate, useParams, useSearchParams } from 'react-router';
import { toast } from 'sonner';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { useContestInfo } from '@/features/contest/hooks/use-contest-info';
import { ActivityTimeline } from '@/features/integrity/components/ActivityTimeline';
import { DeviceList } from '@/features/integrity/components/DeviceList';
import { FlagLine } from '@/features/integrity/components/FlagLine';
import { ParticipantSearch } from '@/features/integrity/components/ParticipantSearch';
import {
  type ActivityUser,
  AddressChip,
  ClockTime,
} from '@/features/integrity/components/parts';
import { flagKey, PERSON_TONES } from '@/features/integrity/display';
import {
  type ActivityScope,
  type TimelineQuery,
  useCanReviewActivity,
  useContestantActivity,
  useOverlap,
  useTimelineExport,
  useTimelinePage,
} from '@/features/integrity/hooks';
import { timelineCsv } from '@/features/integrity/timeline-csv';
import {
  ALL_FILTERS,
  contestSpan,
  devicesOf,
  type EntryFilter,
  gapParts,
  pageRows,
  type Person,
} from '@/features/integrity/timeline-model';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle(
  'integrity.contestant.title',
);

/** Timeline entries on one page. */
const TIMELINE_PAGE = 100;

function parseId(value: string | null | undefined): number | null {
  const n = Number(value);
  return value && Number.isInteger(n) && n > 0 ? n : null;
}

export default function ContestantActivityPage() {
  const { t, lookup: lookupText } = useTranslation();
  const errorMessage = useErrorMessage();
  const params = useParams();
  const contestId = Number(params.contestId);
  const userId = parseId(params.userId);
  const [search, setSearch] = useSearchParams();
  const rawWith = parseId(search.get('with'));
  const withId = rawWith !== null && rawWith !== userId ? rawWith : null;
  const scope: ActivityScope =
    search.get('scope') === 'all' ? 'all' : 'contest';
  const allowed = useCanReviewActivity();

  const first = useContestantActivity(contestId, userId, scope);
  const second = useContestantActivity(contestId, withId, scope);
  const overlap = useOverlap(contestId, userId ?? 0, withId, scope);
  const { contest } = useContestInfo(contestId);

  // The timeline's view: which page (or the moment a jump asked for), which
  // kinds, and which IP. Changing whose timeline it is starts again.
  const [page, setPage] = useState(1);
  const [around, setAround] = useState<string | null>(null);
  const [filters, setFilters] = useState<ReadonlySet<EntryFilter>>(
    () => new Set(ALL_FILTERS),
  );
  const [address, setAddress] = useState<string | null>(null);
  const view = `${userId}-${withId}-${scope}`;
  const [viewKey, setViewKey] = useState(view);
  if (viewKey !== view) {
    setViewKey(view);
    setPage(1);
    setAround(null);
    setAddress(null);
    setFilters(new Set(ALL_FILTERS));
  }

  const query: TimelineQuery = {
    user: userId ?? 0,
    with: withId ?? undefined,
    scope,
    access: filters.has('access'),
    submissions: filters.has('submissions'),
    questions: filters.has('questions'),
    address: address ?? undefined,
    page: around ? undefined : page,
    per_page: TIMELINE_PAGE,
    around: around ?? undefined,
  };
  const timeline = useTimelinePage(contestId, query);
  const exportTimeline = useTimelineExport(contestId);
  const [exporting, setExporting] = useState(false);

  const timelineRef = useRef<HTMLDivElement>(null);
  const [compareOpen, setCompareOpen] = useState(false);
  // Submissions something beside the timeline points at, and the one it last
  // asked to show (counted, so asking again scrolls to it again).
  const [highlighted, setHighlighted] = useState<ReadonlySet<number>>(
    () => new Set(),
  );
  const [shown, setShown] = useState<{ id: number; seq: number } | null>(null);

  const setParam = useCallback(
    (key: string, value: string | null) => {
      setSearch(
        (prev) => {
          const next = new URLSearchParams(prev);
          if (value === null) next.delete(key);
          else next.set(key, value);
          return next;
        },
        { replace: true },
      );
    },
    [setSearch],
  );

  const toggleAddress = useCallback((value: string) => {
    setAddress((current) => (current === value ? null : value));
    setPage(1);
    setAround(null);
  }, []);

  const jumpTo = useCallback((at: string) => {
    setAddress(null);
    setFilters(new Set(ALL_FILTERS));
    setAround(at);
    timelineRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  }, []);

  const pageEntries = timeline.data?.data;
  const showSubmission = useCallback(
    (id: number, at: string) => {
      const onPage = pageEntries?.some(
        (e) => e.type === 'submission' && e.id === id,
      );
      if (!onPage) jumpTo(at);
      setShown((prev) => ({ id, seq: (prev?.seq ?? 0) + 1 }));
    },
    [pageEntries, jumpTo],
  );
  const highlightSubmissions = useCallback(
    (ids: readonly number[] | null) => setHighlighted(new Set(ids ?? [])),
    [],
  );
  const compareWith = useCallback(
    (id: number) => setParam('with', String(id)),
    [setParam],
  );

  if (!allowed) return <Unauthorized />;
  if (userId === null) {
    return <Navigate to={`/contests/${contestId}/integrity`} replace />;
  }

  const comparing = withId !== null;

  return (
    <QueryView
      query={first}
      notFound={t('integrity.contestant.notFound')}
      loading={
        <div className="space-y-4 p-4 md:p-6">
          <Skeleton className="h-8 w-64" />
          <Skeleton className="h-96 w-full" />
        </div>
      }
    >
      {(a) => {
        const b = comparing && second.isSuccess ? second.data : undefined;
        const people = b ? [a, b] : [a];
        const users = people.map((p) => p.user);
        const names = users.map((u) => u.display_name || u.username);
        const window = contest ? contestSpan(contest, serverNow()) : null;
        const devices = devicesOf(people.map((p) => p.devices));
        // What both used marks their rows; a failed comparison shows in its
        // own section.
        const shared = new Set<string>(
          b && overlap.data ? overlap.data.addresses : undefined,
        );
        const lookup = new Map<number, ActivityUser>();
        for (const p of people) {
          lookup.set(p.user.id, p.user);
          for (const other of p.people) lookup.set(other.id, other);
        }

        const pageData = timeline.data;
        const rows = pageData
          ? pageRows(
              pageData.data,
              users.map((u) => u.id),
              {
                previousAt: pageData.previous_at ?? null,
                last:
                  pageData.pagination.page >= pageData.pagination.total_pages,
              },
              window,
            )
          : [];
        const shownEntry =
          shown && pageData && !timeline.isPlaceholderData
            ? pageData.data.find(
                (e) => e.type === 'submission' && e.id === shown.id,
              )
            : undefined;
        const focusEntry =
          shownEntry ??
          (around &&
          pageData &&
          !timeline.isPlaceholderData &&
          pageData.focus_index != null
            ? (pageData.data[pageData.focus_index] ?? null)
            : null);
        const pageSubmissionIds = (pageData?.data ?? []).flatMap((e) =>
          e.type === 'submission' ? [e.id] : [],
        );
        const links: IntegrityTimelineLinks = {
          userIds: users.map((u) => u.id),
          showSubmission,
          highlightSubmissions,
          compareWith,
        };

        const exportCsv = async () => {
          setExporting(true);
          try {
            const entries = await exportTimeline(query);
            downloadCsv(
              timelineCsv(entries, users, devices, window, t, lookupText),
              exportName(contestId, users),
              // A signed clock, "+1:05:09", is no formula.
              { verbatim: [t('integrity.csv.offset')] },
            );
          } catch (err) {
            toast.error(errorMessage(err, t('integrity.exportFailed')));
          } finally {
            setExporting(false);
          }
        };

        return (
          <PageLayout
            pageId="contest-integrity-contestant"
            title={
              b
                ? t('integrity.compare.title', { a: names[0], b: names[1] })
                : names[0]
            }
            back={{
              label: t('page.backTo', { name: t('integrity.title') }),
              link: <Link to={`/contests/${contestId}/integrity`} />,
            }}
            actions={
              <div className="flex flex-wrap items-center gap-2">
                <ScopeToggle
                  scope={scope}
                  onChange={(next) =>
                    setParam('scope', next === 'all' ? 'all' : null)
                  }
                />
                {[a, b].map(
                  (person, i) =>
                    person?.user.is_participant && (
                      <span
                        key={person.user.id}
                        className="inline-flex items-center gap-2 text-sm"
                      >
                        {comparing && (
                          <span className="max-w-40 truncate">{names[i]}</span>
                        )}
                        <DisqualifyButton
                          contestId={contestId}
                          userId={person.user.id}
                          name={names[i]}
                        />
                      </span>
                    ),
                )}
                {comparing ? (
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => setParam('with', null)}
                  >
                    <X className="size-4" aria-hidden />
                    {t('integrity.compare.stop')}
                  </Button>
                ) : (
                  <Popover open={compareOpen} onOpenChange={setCompareOpen}>
                    <PopoverTrigger asChild>
                      <Button variant="outline" size="sm">
                        <GitCompareArrows className="size-4" aria-hidden />
                        {t('integrity.compare.action')}
                      </Button>
                    </PopoverTrigger>
                    <PopoverContent align="end" className="w-80">
                      <p className="mb-2 text-sm font-medium">
                        {t('integrity.compare.pick')}
                      </p>
                      <ParticipantSearch
                        contestId={contestId}
                        excludeId={userId}
                        autoFocus
                        placeholder={t('integrity.search.placeholder')}
                        onSelect={(person) => {
                          setCompareOpen(false);
                          setParam('with', String(person.id));
                        }}
                      />
                    </PopoverContent>
                  </Popover>
                )}
                <Button
                  variant="outline"
                  size="sm"
                  disabled={exporting || (comparing && !b)}
                  onClick={() => void exportCsv()}
                >
                  {exporting ? (
                    <Loader2 className="size-4 animate-spin" aria-hidden />
                  ) : (
                    <Download className="size-4" aria-hidden />
                  )}
                  {t('integrity.export')}
                </Button>
              </div>
            }
          >
            <div className="grid items-start gap-6 lg:grid-cols-[minmax(0,1fr)_22rem]">
              <aside className="space-y-5 lg:sticky lg:top-20 lg:col-start-2 lg:row-start-1 lg:max-h-[calc(100vh-6rem)] lg:overflow-y-auto lg:pr-1">
                <ul className="space-y-1 text-sm">
                  {users.map((u, i) => (
                    <li
                      key={u.id}
                      className="flex flex-wrap items-center gap-2"
                    >
                      {b && (
                        <span
                          aria-hidden
                          className={cn(
                            'size-2 rounded-full',
                            PERSON_TONES[i as Person].dot,
                          )}
                        />
                      )}
                      <span className="text-muted-foreground">
                        @{u.username}
                      </span>
                      {!u.is_participant && (
                        <Badge variant="outline">
                          {t('integrity.contestant.notParticipant')}
                        </Badge>
                      )}
                      {u.is_deleted && (
                        <Badge variant="outline">
                          {t('integrity.contestant.deleted')}
                        </Badge>
                      )}
                    </li>
                  ))}
                </ul>
                {comparing && (
                  <Section title={t('integrity.compare.common')}>
                    <QueryView
                      query={second}
                      notFound={t('integrity.contestant.notFound')}
                      loading={<Skeleton className="h-16 w-full" />}
                    >
                      {() => (
                        <QueryView
                          query={overlap}
                          loading={<Skeleton className="h-16 w-full" />}
                        >
                          {(common) => (
                            <Common
                              addresses={common.addresses}
                              solves={common.solves}
                              names={names}
                              activeAddress={address}
                              onAddress={toggleAddress}
                              onJump={jumpTo}
                            />
                          )}
                        </QueryView>
                      )}
                    </QueryView>
                  </Section>
                )}

                {people.some((p) => p.flags.length > 0) && (
                  <Section title={t('integrity.contestant.flags')}>
                    <div className="space-y-3">
                      {people.map((p, i) =>
                        p.flags.length === 0 ? null : (
                          <div key={p.user.id} className="space-y-1.5">
                            {b && (
                              <p
                                className={cn(
                                  'text-xs font-semibold',
                                  PERSON_TONES[i as Person].text,
                                )}
                              >
                                {names[i]}
                              </p>
                            )}
                            <ShowMoreList items={p.flags} limit={5} step={10}>
                              {(shown) => (
                                <div className="space-y-1.5">
                                  {shown.map((flag) => (
                                    <FlagLine
                                      key={flagKey(flag)}
                                      flag={flag}
                                      contestId={contestId}
                                      subjectId={p.user.id}
                                      people={lookup}
                                      onAddress={toggleAddress}
                                      activeAddress={address}
                                      onJump={jumpTo}
                                      compact
                                    />
                                  ))}
                                </div>
                              )}
                            </ShowMoreList>
                          </div>
                        ),
                      )}
                    </div>
                  </Section>
                )}

                <Section title={t('integrity.device.title')}>
                  <DeviceList
                    devices={devices}
                    names={b ? names : null}
                    sharedAddresses={shared}
                    activeAddress={address}
                    onAddress={toggleAddress}
                    onJump={jumpTo}
                  />
                </Section>

                <Slot
                  name="contest.integrity.contestant"
                  className="flex flex-col gap-4"
                  slotProps={{
                    contestId,
                    userId,
                    withUserId: comparing ? withId : null,
                    timeline: links,
                  }}
                />
              </aside>

              <div
                ref={timelineRef}
                className="min-w-0 scroll-mt-28 lg:col-start-1 lg:row-start-1"
              >
                <QueryView
                  query={timeline}
                  loading={<Skeleton className="h-96 w-full" />}
                >
                  {() => (
                    <ActivityTimeline
                      contestId={contestId}
                      rows={rows}
                      pagination={pageData?.pagination}
                      onPage={(next) => {
                        setAround(null);
                        setPage(next);
                        timelineRef.current?.scrollIntoView({
                          block: 'start',
                        });
                      }}
                      fetching={timeline.isFetching}
                      devices={devices}
                      names={b ? names : null}
                      sharedAddresses={shared}
                      contestStart={
                        window ? new Date(window.start).getTime() : null
                      }
                      address={address}
                      onAddress={toggleAddress}
                      filters={filters}
                      onFilters={(next) => {
                        setFilters(next);
                        setPage(1);
                        setAround(null);
                      }}
                      focusEntry={focusEntry}
                      focusKey={shownEntry ? shown?.seq : undefined}
                      highlighted={highlighted}
                      submissionExtras={(entry) => (
                        <Slot
                          name="contest.integrity.submission"
                          className="mt-1 flex flex-wrap items-center gap-1.5 empty:hidden"
                          slotProps={{
                            contestId,
                            submissionId: entry.id,
                            userId: entry.user_id,
                            pageSubmissionIds,
                            timeline: links,
                          }}
                        />
                      )}
                    />
                  )}
                </QueryView>
              </div>
            </div>

            <p className="text-xs text-muted-foreground">
              {t('integrity.privacy')}
            </p>
          </PageLayout>
        );
      }}
    </QueryView>
  );
}

/** The export's file name: the contest and whose timeline it is. */
function exportName(
  contestId: number,
  users: readonly { username: string }[],
): string {
  const who = users.map((u) => u.username).join('-');
  return `activity-${contestId}-${who}.csv`;
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-2">
      <h2 className="text-sm font-semibold">{title}</h2>
      {children}
    </section>
  );
}

type SharedSolve = {
  problem_id: number;
  problem_label?: string | null;
  problem_title: string;
  first_at: string;
  second_at: string;
};

/** The IPs both used and the problems both solved, with how far apart. */
function Common({
  addresses,
  solves,
  names,
  activeAddress,
  onAddress,
  onJump,
}: {
  addresses: string[];
  solves: SharedSolve[];
  names: string[];
  activeAddress: string | null;
  onAddress: (address: string) => void;
  onJump: (at: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="space-y-3 text-sm">
      <div className="space-y-1">
        <p className="text-xs text-muted-foreground">
          {t('integrity.compare.addresses')}
        </p>
        {addresses.length === 0 ? (
          <p className="text-muted-foreground">{t('integrity.compare.none')}</p>
        ) : (
          <ShowMoreList items={addresses} limit={8} step={24}>
            {(shown) => (
              <div className="flex flex-wrap gap-1.5">
                {shown.map((addr) => (
                  <AddressChip
                    key={addr}
                    address={addr}
                    shared
                    active={activeAddress === addr}
                    onSelect={onAddress}
                  />
                ))}
              </div>
            )}
          </ShowMoreList>
        )}
      </div>
      <div className="space-y-1">
        <p className="text-xs text-muted-foreground">
          {t('integrity.compare.solves')}
        </p>
        {solves.length === 0 ? (
          <p className="text-muted-foreground">{t('integrity.compare.none')}</p>
        ) : (
          <ShowMoreList items={solves} limit={6} step={20}>
            {(shown) => (
              <table className="w-full table-fixed text-xs">
                <thead>
                  <tr className="text-left text-muted-foreground">
                    <th className="w-[30%] py-1 pr-2 font-medium">
                      {t('integrity.compare.problem')}
                    </th>
                    <th
                      className={cn(
                        'truncate py-1 pr-2 font-medium',
                        PERSON_TONES[0].text,
                      )}
                    >
                      {names[0]}
                    </th>
                    <th
                      className={cn(
                        'truncate py-1 pr-2 font-medium',
                        PERSON_TONES[1].text,
                      )}
                    >
                      {names[1]}
                    </th>
                    <th className="w-[24%] py-1 text-right font-medium">
                      {t('integrity.compare.apart')}
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {shown.map((s) => (
                    <SolveRow
                      key={s.problem_id}
                      solve={s}
                      names={names}
                      onJump={onJump}
                    />
                  ))}
                </tbody>
              </table>
            )}
          </ShowMoreList>
        )}
      </div>
    </div>
  );
}

function SolveRow({
  solve,
  names,
  onJump,
}: {
  solve: SharedSolve;
  names: string[];
  onJump: (at: string) => void;
}) {
  const { t } = useTranslation();
  const firstAt = new Date(solve.first_at).getTime();
  const secondAt = new Date(solve.second_at).getTime();
  const apart = Math.abs(secondAt - firstAt);
  const gap = gapParts(apart);
  return (
    <tr className="border-t">
      <td className="truncate py-1.5 pr-2" title={solve.problem_title}>
        {solve.problem_label ?? solve.problem_title}
      </td>
      {(
        [
          [solve.first_at, firstAt, names[0]],
          [solve.second_at, secondAt, names[1]],
        ] as const
      ).map(([iso, at, name]) => (
        <td key={iso + name} className="py-1.5 pr-2">
          <WithTooltip content={t('integrity.compare.jump', { name })}>
            <button
              type="button"
              className="hover:underline"
              aria-label={t('integrity.compare.jump', { name })}
              onClick={() => onJump(iso)}
            >
              <ClockTime at={at} />
            </button>
          </WithTooltip>
        </td>
      ))}
      <td
        className={cn(
          'py-1.5 text-right tabular-nums',
          apart < 10 * 60_000 &&
            'font-semibold text-amber-600 dark:text-amber-400',
        )}
      >
        {t('integrity.compare.gap', {
          hours: gap.hours,
          minutes: gap.minutes,
        })}
      </td>
    </tr>
  );
}

function ScopeToggle({
  scope,
  onChange,
}: {
  scope: ActivityScope;
  onChange: (scope: ActivityScope) => void;
}) {
  const { t } = useTranslation();
  const options: { value: ActivityScope; label: string }[] = [
    { value: 'contest', label: t('integrity.scope.contest') },
    { value: 'all', label: t('integrity.scope.all') },
  ];
  return (
    <div
      role="group"
      aria-label={t('integrity.scope.label')}
      className="inline-flex rounded-md border p-0.5"
    >
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={scope === option.value}
          onClick={() => onChange(option.value)}
          className={cn(
            'rounded-sm px-2.5 py-1 text-xs font-medium transition-colors',
            scope === option.value
              ? 'bg-primary-solid text-primary-solid-foreground'
              : 'text-muted-foreground hover:text-foreground',
          )}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
