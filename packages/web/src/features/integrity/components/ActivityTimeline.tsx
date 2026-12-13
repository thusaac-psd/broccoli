import type { ApiSchemas } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  getVerdictBadge,
  type VerdictOutcome,
} from '@broccoli/web-sdk/submission';
import { Badge, PaginatedList, Timestamp } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import {
  Flag,
  FlagTriangleRight,
  KeyRound,
  LogIn,
  LogOut,
  MapPin,
  MessageCircleQuestion,
  Send,
  ShieldAlert,
  X,
} from 'lucide-react';
import { type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router';

import { clientText, deviceLabel, entryTitle, PERSON_TONES } from '../display';
import {
  addressOf,
  ALL_FILTERS,
  type ApiEntry,
  contestOffset,
  type Device,
  deviceKey,
  type EntryFilter,
  type Person,
  sessionOf,
  summarizeClient,
  type TimelineRow,
} from '../timeline-model';
import { AddressChip, ClockTime, DeviceDot } from './parts';

/**
 * One page of what the contestant (or both, when comparing) did, oldest
 * first, with the contest's start and end in place. Each row says when (the
 * time of day and how far into the contest), what, from which device and IP.
 * The kinds and the IP filter run on the server, so the page count is true.
 */
export function ActivityTimeline({
  contestId,
  rows,
  pagination,
  onPage,
  fetching,
  devices,
  names,
  sharedAddresses,
  contestStart,
  address,
  onAddress,
  filters,
  onFilters,
  focusEntry,
  focusKey,
  highlighted,
  submissionExtras,
}: {
  contestId: number;
  rows: TimelineRow[];
  pagination: Pagination | undefined;
  onPage: (page: number) => void;
  fetching: boolean;
  devices: Device[];
  names: string[] | null;
  sharedAddresses: ReadonlySet<string>;
  contestStart: number | null;
  address: string | null;
  onAddress: (address: string) => void;
  filters: ReadonlySet<EntryFilter>;
  onFilters: (next: ReadonlySet<EntryFilter>) => void;
  /** The entry a jump landed on, to scroll to and mark. */
  focusEntry: ApiEntry | null;
  /** Changes when the same entry is asked for again, to scroll to it again. */
  focusKey?: number;
  /** Submissions to mark while something beside the timeline points at them. */
  highlighted?: ReadonlySet<number>;
  /** What other parts of the page add under a submission. */
  submissionExtras?: (entry: SubmissionEntry) => ReactNode;
}) {
  const { t } = useTranslation();
  const deviceOf = useMemo(() => {
    const map = new Map<string, Device>();
    for (const d of devices)
      map.set(deviceKey(d.person, d.session_id ?? null), d);
    return (person: Person, entry: ApiEntry) =>
      map.get(deviceKey(person, sessionOf(entry)));
  }, [devices]);

  const listRef = useRef<HTMLOListElement>(null);
  const [marked, setMarked] = useState<ApiEntry | null>(null);
  useEffect(() => {
    if (!focusEntry) return;
    setMarked(focusEntry);
    const timer = setTimeout(() => setMarked(null), 2500);
    return () => clearTimeout(timer);
  }, [focusEntry, focusKey]);
  useEffect(() => {
    if (!marked) return;
    listRef.current
      ?.querySelector<HTMLElement>(`[data-key="${entryKey(marked)}"]`)
      ?.scrollIntoView({ behavior: 'smooth', block: 'center' });
  }, [marked, focusKey]);

  const toggle = (filter: EntryFilter) => {
    const next = new Set(filters);
    if (next.has(filter)) next.delete(filter);
    else next.add(filter);
    onFilters(next);
  };
  const filterLabel: Record<EntryFilter, string> = {
    access: t('integrity.timeline.filter.access'),
    submissions: t('integrity.timeline.filter.submissions'),
    questions: t('integrity.timeline.filter.questions'),
  };

  let lastDay = '';

  return (
    <section className="rounded-lg border bg-card">
      <header className="flex flex-wrap items-center gap-2 border-b px-4 py-2.5">
        <h2 className="text-sm font-semibold">
          {t('integrity.timeline.title')}
        </h2>
        {pagination && (
          <span className="text-xs tabular-nums text-muted-foreground">
            {t('integrity.timeline.count', { count: pagination.total })}
          </span>
        )}
        {address && (
          <span className="flex items-center gap-1.5 rounded-md bg-muted px-2 py-0.5 text-xs">
            {t('integrity.timeline.onlyAddress')}
            <AddressChip
              address={address}
              shared={sharedAddresses.has(address)}
            />
            <button
              type="button"
              className="inline-flex items-center gap-0.5 text-muted-foreground hover:text-foreground"
              onClick={() => onAddress(address)}
            >
              <X className="size-3" aria-hidden />
              {t('integrity.timeline.showAll')}
            </button>
          </span>
        )}
        <div
          className="ml-auto flex flex-wrap gap-1"
          role="group"
          aria-label={t('integrity.timeline.filter.label')}
        >
          {ALL_FILTERS.map((filter) => (
            <button
              key={filter}
              type="button"
              aria-pressed={filters.has(filter)}
              onClick={() => toggle(filter)}
              className={cn(
                'rounded-full border px-2.5 py-0.5 text-xs font-medium transition-colors',
                filters.has(filter)
                  ? 'border-primary bg-primary/10 text-foreground'
                  : 'text-muted-foreground hover:bg-accent',
              )}
            >
              {filterLabel[filter]}
            </button>
          ))}
        </div>
      </header>
      <div className={cn('px-4 py-2', fetching && 'opacity-60')}>
        {rows.every((r) => r.kind === 'marker') ? (
          <p className="py-6 text-center text-sm text-muted-foreground">
            {t('integrity.timeline.empty')}
          </p>
        ) : (
          <PaginatedList
            items={rows}
            pagination={pagination}
            onPageChange={onPage}
            loading={fetching}
          >
            {(pageRows) => (
              <ol ref={listRef}>
                {pageRows.map((row) => {
                  const day = new Date(row.at).toDateString();
                  const newDay = day !== lastDay;
                  lastDay = day;
                  if (row.kind === 'marker') {
                    return (
                      <li key={`m-${row.marker}`}>
                        {newDay && <DayHeader at={row.at} />}
                        <div className="flex items-center gap-3 py-1.5">
                          <div className="w-20 shrink-0 text-right text-xs sm:w-24">
                            <ClockTime at={row.at} />
                          </div>
                          <div className="flex flex-1 items-center gap-2 text-xs font-semibold text-primary">
                            <span className="h-px flex-1 bg-primary/30" />
                            {row.marker === 'start' ? (
                              <Flag className="size-3.5" aria-hidden />
                            ) : (
                              <FlagTriangleRight
                                className="size-3.5"
                                aria-hidden
                              />
                            )}
                            {row.marker === 'start'
                              ? t('integrity.timeline.contestStarted')
                              : t('integrity.timeline.contestEnded')}
                            <span className="h-px flex-1 bg-primary/30" />
                          </div>
                        </div>
                      </li>
                    );
                  }
                  const { entry, person } = row;
                  const device = deviceOf(person, entry);
                  const addr = addressOf(entry);
                  const key = entryKey(entry);
                  const pointed =
                    entry.type === 'submission' &&
                    (highlighted?.has(entry.id) ?? false);
                  return (
                    <li key={key} data-key={key}>
                      {newDay && <DayHeader at={row.at} />}
                      <div
                        className={cn(
                          'flex gap-3 rounded-md px-2 py-1.5 transition-colors',
                          names && PERSON_TONES[person].bg,
                          names && 'my-0.5',
                          pointed && 'ring-2 ring-inset ring-primary/70',
                          marked &&
                            entryKey(marked) === key &&
                            'bg-amber-500/20',
                        )}
                      >
                        <div className="w-20 shrink-0 text-right sm:w-24">
                          <ClockTime at={row.at} className="text-xs" />
                          {contestStart !== null && (
                            <div className="font-mono text-2xs tabular-nums text-muted-foreground">
                              {contestOffset(row.at - contestStart)}
                            </div>
                          )}
                        </div>
                        <div className="flex shrink-0 flex-col items-center pt-0.5">
                          <EntryIcon entry={entry} />
                        </div>
                        <div className="min-w-0 flex-1 text-sm">
                          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                            {names && (
                              <span
                                className={cn(
                                  'text-xs font-semibold',
                                  PERSON_TONES[person].text,
                                )}
                              >
                                {names[person]}
                              </span>
                            )}
                            <EntryText
                              entry={entry}
                              contestId={contestId}
                              t={t}
                            />
                          </div>
                          {(addr || device) && (
                            <div className="mt-0.5 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                              {addr && (
                                <AddressChip
                                  address={addr}
                                  shared={sharedAddresses.has(addr)}
                                  active={address === addr}
                                  onSelect={onAddress}
                                />
                              )}
                              {device && (
                                <span className="inline-flex items-center gap-1">
                                  <DeviceDot
                                    device={device}
                                    className="size-2"
                                  />
                                  {deviceLabel(t, device)}
                                </span>
                              )}
                              {entry.type === 'event' &&
                                entry.kind === 'signed_in' && (
                                  <span>
                                    {clientText(
                                      t,
                                      summarizeClient(entry.user_agent),
                                    )}
                                  </span>
                                )}
                            </div>
                          )}
                          {entry.type === 'submission' &&
                            submissionExtras?.(entry)}
                        </div>
                        {entry.type === 'submission' && (
                          <div className="shrink-0 pt-0.5">
                            <VerdictBadge entry={entry} />
                          </div>
                        )}
                      </div>
                    </li>
                  );
                })}
              </ol>
            )}
          </PaginatedList>
        )}
      </div>
    </section>
  );
}

function DayHeader({ at }: { at: number }) {
  return (
    <div className="py-1 text-xs font-semibold text-muted-foreground">
      <Timestamp value={new Date(at).toISOString()} format="longDate" />
    </div>
  );
}

type Pagination = ApiSchemas['Pagination'];
type SubmissionEntry = Extract<ApiEntry, { type: 'submission' }>;

function entryKey(entry: ApiEntry): string {
  return `${entry.type}-${entry.user_id}-${entry.id}`;
}

function EntryIcon({ entry }: { entry: ApiEntry }) {
  const base = 'size-4';
  switch (entry.type) {
    case 'submission':
      return <Send className={cn(base, 'text-primary')} aria-hidden />;
    case 'question':
      return (
        <MessageCircleQuestion
          className={cn(base, 'text-sky-600')}
          aria-hidden
        />
      );
    case 'event':
      switch (entry.kind) {
        case 'signed_in':
          return <LogIn className={cn(base, 'text-emerald-600')} aria-hidden />;
        case 'signed_out':
          return (
            <LogOut className={cn(base, 'text-muted-foreground')} aria-hidden />
          );
        case 'sign_in_failed':
          return (
            <KeyRound className={cn(base, 'text-destructive')} aria-hidden />
          );
        case 'session_revoked':
          return (
            <ShieldAlert className={cn(base, 'text-destructive')} aria-hidden />
          );
        case 'address_changed':
          return <MapPin className={cn(base, 'text-amber-600')} aria-hidden />;
        default:
          return entry.kind satisfies never;
      }
    default:
      return entry satisfies never;
  }
}

/** A submission's verdict, in the column on the right of the timeline. */
function VerdictBadge({
  entry,
}: {
  entry: Extract<ApiEntry, { type: 'submission' }>;
}) {
  const { t, lookup } = useTranslation();
  const badge = getVerdictBadge(
    { verdict: entry.verdict, status: entry.status } as VerdictOutcome,
    { t, lookup },
  );
  return <Badge variant={badge.variant}>{badge.label}</Badge>;
}

function EntryText({
  entry,
  contestId,
  t,
}: {
  entry: ApiEntry;
  contestId: number;
  t: ReturnType<typeof useTranslation>['t'];
}): ReactNode {
  switch (entry.type) {
    case 'submission': {
      const s = entry;
      return (
        <>
          <Link
            to={`/contests/${contestId}/submissions/${s.id}`}
            className="font-medium hover:text-primary hover:underline"
          >
            {entryTitle(t, entry)}
          </Link>
          <span className="font-mono text-xs text-muted-foreground">
            {s.language}
          </span>
        </>
      );
    }
    case 'question':
      return (
        <>
          <Link
            to={`/contests/${contestId}/qa`}
            className="font-medium hover:text-primary hover:underline"
          >
            {entryTitle(t, entry)}
          </Link>
          <span className="min-w-0 truncate text-muted-foreground">
            {t('integrity.timeline.quoted', { text: entry.excerpt })}
          </span>
        </>
      );
    case 'event': {
      const alarming =
        entry.kind === 'sign_in_failed' || entry.kind === 'session_revoked';
      return (
        <span className={cn('font-medium', alarming && 'text-destructive')}>
          {entryTitle(t, entry)}
        </span>
      );
    }
    default:
      return entry satisfies never;
  }
}
