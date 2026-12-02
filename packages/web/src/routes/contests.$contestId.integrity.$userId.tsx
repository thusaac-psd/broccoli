import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Popover,
  PopoverContent,
  PopoverTrigger,
  QueryView,
  Skeleton,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import {
  ArrowLeft,
  Download,
  GitCompareArrows,
  ShieldCheck,
  X,
} from 'lucide-react';
import { type ReactNode, useCallback, useRef, useState } from 'react';
import { Link, Navigate, useParams, useSearchParams } from 'react-router';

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
  ShowMore,
} from '@/features/integrity/components/parts';
import { flagKey, PERSON_TONES } from '@/features/integrity/display';
import {
  type ActivityScope,
  useCanReviewActivity,
  useContestantActivity,
} from '@/features/integrity/hooks';
import { useShowMore } from '@/features/integrity/show-more';
import { timelineCsv } from '@/features/integrity/timeline-csv';
import {
  commonAddresses,
  type ContestantActivity,
  devicesOf,
  gapParts,
  mergeTimeline,
  sharedSolves,
} from '@/features/integrity/timeline-model';
import { downloadCsv } from '@/lib/csv';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle(
  'integrity.contestant.title',
);

function parseId(value: string | null | undefined): number | null {
  const n = Number(value);
  return value && Number.isInteger(n) && n > 0 ? n : null;
}

export default function ContestantActivityPage() {
  const { t } = useTranslation();
  const params = useParams();
  const contestId = Number(params.contestId);
  const userId = parseId(params.userId);
  const [search, setSearch] = useSearchParams();
  const withId = parseId(search.get('with'));
  const scope: ActivityScope =
    search.get('scope') === 'all' ? 'all' : 'contest';
  const allowed = useCanReviewActivity();

  const first = useContestantActivity(contestId, userId, scope);
  const second = useContestantActivity(
    contestId,
    withId !== userId ? withId : null,
    scope,
  );
  const { contest } = useContestInfo(contestId);

  const [address, setAddress] = useState<string | null>(null);
  const [focusAt, setFocusAt] = useState<number | null>(null);
  const timelineRef = useRef<HTMLDivElement>(null);
  const [compareOpen, setCompareOpen] = useState(false);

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

  const toggleAddress = useCallback(
    (value: string) =>
      setAddress((current) => (current === value ? null : value)),
    [],
  );

  const jumpTo = useCallback((at: number) => {
    setAddress(null);
    setFocusAt(at);
    timelineRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  }, []);

  if (!allowed) return <Unauthorized />;
  if (userId === null) {
    return <Navigate to={`/contests/${contestId}/integrity`} replace />;
  }

  const comparing = withId !== null && withId !== userId;

  return (
    <QueryView
      query={first}
      notFound={t('integrity.contestant.notFound')}
      loading={
        <div className="space-y-4 p-4 md:p-6">
          <Skeleton className="h-8 w-64" />
          <Skeleton className="h-40 w-full" />
          <Skeleton className="h-96 w-full" />
        </div>
      }
    >
      {(a) => {
        const b: ContestantActivity | undefined = comparing
          ? second.data
          : undefined;
        const people = b ? [a, b] : [a];
        const names = people.map((p) => p.user.display_name || p.user.username);
        const window = contest
          ? { start: contest.start_time, end: contest.end_time }
          : null;
        const entries = mergeTimeline(people, window);
        const devices = people.flatMap((p, i) => devicesOf(p, i as 0 | 1));
        const shared = b ? new Set(commonAddresses(a, b)) : new Set<string>();
        const solves = b ? sharedSolves(a, b) : [];
        const lookup = new Map<number, ActivityUser>();
        for (const p of people) {
          lookup.set(p.user.id, p.user);
          for (const other of p.people) lookup.set(other.id, other);
        }

        return (
          <PageLayout
            pageId="contest-integrity-contestant"
            title={
              b
                ? t('integrity.compare.title', { a: names[0], b: names[1] })
                : names[0]
            }
            icon={<ShieldCheck className="h-6 w-6 text-primary" />}
            actions={
              <div className="flex flex-wrap items-center gap-2">
                <ScopeToggle
                  scope={scope}
                  onChange={(next) =>
                    setParam('scope', next === 'all' ? 'all' : null)
                  }
                />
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
                  onClick={() =>
                    downloadCsv(
                      timelineCsv(entries, people, devices, window, t),
                      `activity-${contestId}-${people.map((p) => p.user.username).join('-')}.csv`,
                    )
                  }
                >
                  <Download className="size-4" aria-hidden />
                  {t('integrity.export')}
                </Button>
              </div>
            }
          >
            <div className="-mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-muted-foreground">
              <Link
                to={`/contests/${contestId}/integrity`}
                className="inline-flex items-center gap-1 hover:text-foreground"
              >
                <ArrowLeft className="size-3.5" aria-hidden />
                {t('integrity.title')}
              </Link>
              {people.map((p, i) => (
                <span
                  key={p.user.id}
                  className="inline-flex items-center gap-1.5"
                >
                  <span aria-hidden>·</span>
                  {b && (
                    <span
                      aria-hidden
                      className={cn(
                        'size-2 rounded-full',
                        PERSON_TONES[i as 0 | 1].dot,
                      )}
                    />
                  )}
                  <span>@{p.user.username}</span>
                  {!p.user.is_participant && (
                    <Badge variant="outline">
                      {t('integrity.contestant.notParticipant')}
                    </Badge>
                  )}
                  {p.user.is_deleted && (
                    <Badge variant="outline">
                      {t('integrity.contestant.deleted')}
                    </Badge>
                  )}
                </span>
              ))}
            </div>

            {comparing && second.isPending && (
              <Skeleton className="h-24 w-full" />
            )}

            {b && (
              <Card>
                <CardHeader className="pb-3">
                  <CardTitle className="text-base">
                    {t('integrity.compare.common')}
                  </CardTitle>
                  <CardDescription>
                    {t('integrity.compare.commonDescription')}
                  </CardDescription>
                </CardHeader>
                <CardContent className="grid gap-6 md:grid-cols-2">
                  <div className="space-y-2">
                    <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                      {t('integrity.compare.addresses')}
                    </p>
                    {shared.size === 0 ? (
                      <p className="text-sm text-muted-foreground">
                        {t('integrity.compare.noAddresses')}
                      </p>
                    ) : (
                      <AddressChips
                        addresses={[...shared]}
                        active={address}
                        onSelect={toggleAddress}
                      />
                    )}
                  </div>
                  <div className="space-y-2">
                    <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                      {t('integrity.compare.solves')}
                    </p>
                    {solves.length === 0 ? (
                      <p className="text-sm text-muted-foreground">
                        {t('integrity.compare.noSolves')}
                      </p>
                    ) : (
                      <table className="w-full text-sm">
                        <thead>
                          <tr className="text-left text-xs text-muted-foreground">
                            <th className="py-1 pr-2 font-medium">
                              {t('integrity.compare.problem')}
                            </th>
                            <th
                              className={cn(
                                'py-1 pr-2 font-medium',
                                PERSON_TONES[0].text,
                              )}
                            >
                              {names[0]}
                            </th>
                            <th
                              className={cn(
                                'py-1 pr-2 font-medium',
                                PERSON_TONES[1].text,
                              )}
                            >
                              {names[1]}
                            </th>
                            <th className="py-1 font-medium">
                              {t('integrity.compare.apart')}
                            </th>
                          </tr>
                        </thead>
                        <tbody>
                          {solves.map((s) => {
                            const gap = gapParts(s.gap);
                            return (
                              <tr key={s.problemId} className="border-t">
                                <td className="py-1.5 pr-2">
                                  {s.label ? `${s.label}. ` : ''}
                                  {s.title}
                                </td>
                                <td className="py-1.5 pr-2">
                                  <button
                                    type="button"
                                    className="hover:underline"
                                    aria-label={t('integrity.compare.jump', {
                                      name: names[0],
                                    })}
                                    onClick={() => jumpTo(s.at[0])}
                                  >
                                    <ClockTime at={s.at[0]} />
                                  </button>
                                </td>
                                <td className="py-1.5 pr-2">
                                  <button
                                    type="button"
                                    className="hover:underline"
                                    aria-label={t('integrity.compare.jump', {
                                      name: names[1],
                                    })}
                                    onClick={() => jumpTo(s.at[1])}
                                  >
                                    <ClockTime at={s.at[1]} />
                                  </button>
                                </td>
                                <td
                                  className={cn(
                                    'py-1.5 tabular-nums',
                                    s.gap < 10 * 60_000 &&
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
                          })}
                        </tbody>
                      </table>
                    )}
                  </div>
                </CardContent>
              </Card>
            )}

            {people.some((p) => p.flags.length > 0) && (
              <Card>
                <CardHeader className="pb-3">
                  <CardTitle className="text-base">
                    {t('integrity.leads.title')}
                  </CardTitle>
                  <CardDescription>
                    {t('integrity.leads.description')}
                  </CardDescription>
                </CardHeader>
                <CardContent className="space-y-3">
                  {people.map((p, i) =>
                    p.flags.length === 0 ? null : (
                      <div key={p.user.id} className="space-y-2">
                        {b && (
                          <p
                            className={cn(
                              'text-xs font-semibold',
                              PERSON_TONES[i as 0 | 1].text,
                            )}
                          >
                            {names[i]}
                          </p>
                        )}
                        <PagedList items={p.flags} step={5}>
                          {(flag) => (
                            <FlagLine
                              key={flagKey(flag)}
                              flag={flag}
                              contestId={contestId}
                              subjectId={p.user.id}
                              people={lookup}
                              onAddress={toggleAddress}
                              activeAddress={address}
                              onJump={jumpTo}
                              compact={!!b}
                            />
                          )}
                        </PagedList>
                      </div>
                    ),
                  )}
                </CardContent>
              </Card>
            )}

            <DeviceList
              devices={devices}
              names={b ? names : null}
              sharedAddresses={shared}
              activeAddress={address}
              onAddress={toggleAddress}
              onJump={jumpTo}
            />

            <div ref={timelineRef} className="scroll-mt-28">
              <ActivityTimeline
                contestId={contestId}
                entries={entries}
                devices={devices}
                names={b ? names : null}
                sharedAddresses={shared}
                contestStart={window ? new Date(window.start).getTime() : null}
                address={address}
                onAddress={toggleAddress}
                focusAt={focusAt}
                truncated={people.some((p) => p.truncated)}
                scope={scope}
              />
            </div>

            <Slot
              name="contest.integrity.contestant"
              className="flex flex-col gap-4"
              slotProps={{
                contestId,
                userId,
                withUserId: comparing ? withId : undefined,
              }}
            />

            <p className="text-xs text-muted-foreground">
              {t('integrity.privacy')}
            </p>
          </PageLayout>
        );
      }}
    </QueryView>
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
      role="radiogroup"
      aria-label={t('integrity.scope.label')}
      className="inline-flex rounded-md border p-0.5"
    >
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={scope === option.value}
          onClick={() => onChange(option.value)}
          className={cn(
            'rounded-sm px-2.5 py-1 text-xs font-medium transition-colors',
            scope === option.value
              ? 'bg-primary text-primary-foreground'
              : 'text-muted-foreground hover:text-foreground',
          )}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

/** A list of rows shown `step` at a time. */
function PagedList<T>({
  items,
  step,
  children,
}: {
  items: readonly T[];
  step: number;
  children: (item: T) => ReactNode;
}) {
  const page = useShowMore(items, step);
  return (
    <>
      {page.visible.map(children)}
      <ShowMore state={page} />
    </>
  );
}

/** Addresses as chips, a dozen at a time. */
function AddressChips({
  addresses,
  active,
  onSelect,
}: {
  addresses: string[];
  active: string | null;
  onSelect: (address: string) => void;
}) {
  const page = useShowMore(addresses, 12);
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap gap-1.5">
        {page.visible.map((addr) => (
          <AddressChip
            key={addr}
            address={addr}
            shared
            active={active === addr}
            onSelect={onSelect}
          />
        ))}
      </div>
      <ShowMore state={page} />
    </div>
  );
}
