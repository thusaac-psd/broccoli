import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  getVerdictBadge,
  type VerdictOutcome,
} from '@broccoli/web-sdk/submission';
import {
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Timestamp,
} from '@broccoli/web-sdk/ui';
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

import { clientText, deviceLabel, PERSON_TONES } from '../display';
import type { ActivityScope } from '../hooks';
import { useShowMore } from '../show-more';
import {
  addressOf,
  contestOffset,
  type Device,
  type EntryFilter,
  sessionOf,
  summarizeClient,
  type TimelineEntry,
  visibleEntries,
} from '../timeline-model';
import { AddressChip, ClockTime, DeviceDot, ShowMore } from './parts';

/** Entries rendered at a time: a long history is up to 2,000. */
const PAGE = 200;

const ALL_FILTERS: EntryFilter[] = ['access', 'submissions', 'questions'];

/**
 * Everything the contestant (or both, when comparing) did, oldest first,
 * with the contest's start and end in place. Each row says when (the time of
 * day and how far into the contest), what, from which device and address.
 */
export function ActivityTimeline({
  contestId,
  entries,
  devices,
  names,
  sharedAddresses,
  contestStart,
  address,
  onAddress,
  focusAt,
  truncated,
  scope,
}: {
  contestId: number;
  entries: TimelineEntry[];
  devices: Device[];
  names: string[] | null;
  sharedAddresses: ReadonlySet<string>;
  contestStart: number | null;
  address: string | null;
  onAddress: (address: string) => void;
  focusAt: number | null;
  truncated: boolean;
  scope: ActivityScope;
}) {
  const { t, lookup } = useTranslation();
  const [filters, setFilters] = useState<ReadonlySet<EntryFilter>>(
    () => new Set(ALL_FILTERS),
  );
  const shown = useMemo(
    () => visibleEntries(entries, filters, address),
    [entries, filters, address],
  );
  const page = useShowMore(shown, PAGE);
  const deviceOf = useMemo(() => {
    const map = new Map<string, Device>();
    for (const d of devices) map.set(`${d.person}:${d.sessionId}`, d);
    return (entry: TimelineEntry) =>
      entry.type === 'marker'
        ? undefined
        : map.get(`${entry.person}:${sessionOf(entry)}`);
  }, [devices]);

  // Scroll the first entry at or after `focusAt` into view and mark it.
  const listRef = useRef<HTMLOListElement>(null);
  const [marked, setMarked] = useState<number | null>(null);
  useEffect(() => {
    if (focusAt === null) return;
    const target = shown.findIndex((e) => e.at >= focusAt);
    const index = target === -1 ? shown.length - 1 : target;
    if (index < 0) return;
    page.reveal(index);
    setMarked(index);
    const timer = setTimeout(() => setMarked(null), 2500);
    return () => clearTimeout(timer);
    // Only a new focus request moves the view, not a filter change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusAt]);
  // Scroll once the marked entry is rendered, which a reveal can delay.
  useEffect(() => {
    if (marked === null) return;
    listRef.current
      ?.querySelector<HTMLElement>(`[data-index="${marked}"]`)
      ?.scrollIntoView({ behavior: 'smooth', block: 'center' });
  }, [marked, focusAt]);

  const toggle = (filter: EntryFilter) =>
    setFilters((current) => {
      const next = new Set(current);
      if (next.has(filter)) next.delete(filter);
      else next.add(filter);
      return next;
    });
  const filterLabel: Record<EntryFilter, string> = {
    access: t('integrity.timeline.filter.access'),
    submissions: t('integrity.timeline.filter.submissions'),
    questions: t('integrity.timeline.filter.questions'),
  };

  let lastDay = '';

  return (
    <Card>
      <CardHeader className="pb-3">
        <div className="flex flex-wrap items-center gap-2">
          <CardTitle className="text-base">
            {t('integrity.timeline.title')}
          </CardTitle>
          <div
            className="ml-auto flex flex-wrap gap-1.5"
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
                  'rounded-full border px-3 py-1 text-xs font-medium transition-colors',
                  filters.has(filter)
                    ? 'border-primary bg-primary/10 text-foreground'
                    : 'text-muted-foreground hover:bg-accent',
                )}
              >
                {filterLabel[filter]}
              </button>
            ))}
          </div>
        </div>
        <CardDescription>
          {scope === 'contest'
            ? t('integrity.timeline.descriptionContest')
            : t('integrity.timeline.descriptionAll')}
        </CardDescription>
        {address && (
          <div className="mt-2 flex items-center gap-2 rounded-md bg-muted px-3 py-2 text-sm">
            <span>{t('integrity.timeline.onlyAddress')}</span>
            <AddressChip
              address={address}
              shared={sharedAddresses.has(address)}
            />
            <Button
              variant="ghost"
              size="sm"
              className="ml-auto h-7 px-2"
              onClick={() => onAddress(address)}
            >
              <X className="size-3.5" aria-hidden />
              {t('integrity.timeline.showAll')}
            </Button>
          </div>
        )}
      </CardHeader>
      <CardContent>
        {truncated && (
          <p className="mb-3 rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs">
            {t('integrity.timeline.truncated')}
          </p>
        )}
        {shown.every((e) => e.type === 'marker') ? (
          <p className="py-6 text-center text-sm text-muted-foreground">
            {t('integrity.timeline.empty')}
          </p>
        ) : (
          <>
            <ol
              ref={listRef}
              className="relative -mx-2 max-h-[75vh] overflow-y-auto px-2"
            >
              {page.visible.map((entry, index) => {
                const day = new Date(entry.at).toDateString();
                const newDay = day !== lastDay;
                lastDay = day;
                const device = deviceOf(entry);
                const addr = addressOf(entry);
                return (
                  <li key={entryKey(entry)} data-index={index}>
                    {newDay && (
                      <div className="sticky top-0 z-[1] -mx-2 bg-card/95 px-2 py-1 text-xs font-semibold text-muted-foreground backdrop-blur">
                        <Timestamp value={entry.at} format="longDate" />
                      </div>
                    )}
                    {entry.type === 'marker' ? (
                      <div className="flex items-center gap-3 py-2">
                        <div className="w-20 shrink-0 text-right text-xs sm:w-28">
                          <ClockTime at={entry.at} />
                        </div>
                        <div className="flex flex-1 items-center gap-2 text-xs font-semibold uppercase tracking-wide text-primary">
                          <span className="h-px flex-1 bg-primary/30" />
                          {entry.marker === 'start' ? (
                            <Flag className="size-3.5" aria-hidden />
                          ) : (
                            <FlagTriangleRight
                              className="size-3.5"
                              aria-hidden
                            />
                          )}
                          {entry.marker === 'start'
                            ? t('integrity.timeline.contestStarted')
                            : t('integrity.timeline.contestEnded')}
                          <span className="h-px flex-1 bg-primary/30" />
                        </div>
                      </div>
                    ) : (
                      <div
                        className={cn(
                          'flex gap-3 rounded-md px-2 py-2 transition-colors',
                          marked === index && 'bg-amber-500/15',
                          names && PERSON_TONES[entry.person].bg,
                          names && 'my-0.5',
                        )}
                      >
                        <div className="w-20 shrink-0 text-right sm:w-28">
                          <ClockTime at={entry.at} className="text-xs" />
                          {contestStart !== null && (
                            <div className="font-mono text-[10px] tabular-nums text-muted-foreground">
                              {contestOffset(entry.at - contestStart)}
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
                                  PERSON_TONES[entry.person].text,
                                )}
                              >
                                {names[entry.person]}
                              </span>
                            )}
                            <EntryText
                              entry={entry}
                              contestId={contestId}
                              t={t}
                              lookup={lookup}
                            />
                          </div>
                          {(addr || device) && (
                            <div className="mt-1 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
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
                                entry.event.kind === 'signed_in' && (
                                  <span>
                                    {clientText(
                                      t,
                                      summarizeClient(entry.event.user_agent),
                                    )}
                                  </span>
                                )}
                            </div>
                          )}
                        </div>
                      </div>
                    )}
                  </li>
                );
              })}
            </ol>
            <ShowMore state={page} className="mt-3 border-t pt-3" />
          </>
        )}
      </CardContent>
    </Card>
  );
}

function entryKey(entry: TimelineEntry): string {
  switch (entry.type) {
    case 'event':
      return `e${entry.person}-${entry.event.id}`;
    case 'submission':
      return `s${entry.person}-${entry.submission.id}`;
    case 'question':
      return `q${entry.person}-${entry.question.id}`;
    case 'marker':
      return `m-${entry.marker}`;
    default:
      return entry satisfies never;
  }
}

function EntryIcon({
  entry,
}: {
  entry: Exclude<TimelineEntry, { type: 'marker' }>;
}) {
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
      switch (entry.event.kind) {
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
          return entry.event.kind satisfies never;
      }
    default:
      return entry satisfies never;
  }
}

function EntryText({
  entry,
  contestId,
  t,
  lookup,
}: {
  entry: Exclude<TimelineEntry, { type: 'marker' }>;
  contestId: number;
  t: ReturnType<typeof useTranslation>['t'];
  lookup: ReturnType<typeof useTranslation>['lookup'];
}): ReactNode {
  switch (entry.type) {
    case 'submission': {
      const s = entry.submission;
      const badge = getVerdictBadge(
        { verdict: s.verdict, status: s.status } as VerdictOutcome,
        { t, lookup },
      );
      return (
        <>
          <Link
            to={`/contests/${contestId}/submissions/${s.id}`}
            className="font-medium hover:text-primary hover:underline"
          >
            {t('integrity.timeline.submitted', {
              problem: s.problem_label
                ? `${s.problem_label}. ${s.problem_title}`
                : s.problem_title,
            })}
          </Link>
          <span className="font-mono text-xs text-muted-foreground">
            {s.language}
          </span>
          <Badge variant={badge.variant}>{badge.label}</Badge>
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
            {t('integrity.timeline.asked')}
          </Link>
          <span className="min-w-0 truncate text-muted-foreground">
            {t('integrity.timeline.quoted', { text: entry.question.excerpt })}
          </span>
        </>
      );
    case 'event':
      switch (entry.event.kind) {
        case 'signed_in':
          return (
            <span className="font-medium">
              {entry.event.via === 'device'
                ? t('integrity.timeline.signedInDevice')
                : t('integrity.timeline.signedInPassword')}
            </span>
          );
        case 'sign_in_failed':
          return (
            <span className="font-medium text-destructive">
              {t('integrity.timeline.signInFailed')}
            </span>
          );
        case 'signed_out':
          return (
            <span className="font-medium">
              {t('integrity.timeline.signedOut')}
            </span>
          );
        case 'session_revoked':
          return (
            <span className="font-medium text-destructive">
              {t('integrity.timeline.revoked')}
            </span>
          );
        case 'address_changed':
          return (
            <span className="font-medium">
              {t('integrity.timeline.addressChanged')}
            </span>
          );
        default:
          return entry.event.kind satisfies never;
      }
    default:
      return entry satisfies never;
  }
}
