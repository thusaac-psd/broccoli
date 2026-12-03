import type { ApiSchemas } from '@broccoli/web-sdk/api';

/**
 * The integrity review's timeline as the page shows it: one page of entries
 * from the server, with the contest's start and end placed where they fall,
 * and how to read an entry's address, session and client. Pure, so it is
 * tested without a browser.
 */

export type ActivityFlag = ApiSchemas['Flag'];
export type ApiEntry = ApiSchemas['TimelineEntry'];
export type ActivityDevice = ApiSchemas['ActivityDevice'];

/** Which of the (at most two) people an entry or device belongs to. */
export type Person = 0 | 1;

export interface Device extends ActivityDevice {
  person: Person;
}

/** The kinds of entry the timeline can show or hide. */
export type EntryFilter = 'access' | 'submissions' | 'questions';

export const ALL_FILTERS: readonly EntryFilter[] = [
  'access',
  'submissions',
  'questions',
];

export type TimelineRow =
  | { kind: 'entry'; entry: ApiEntry; at: number; person: Person }
  | { kind: 'marker'; marker: 'start' | 'end'; at: number };

const ms = (iso: string) => new Date(iso).getTime();

/**
 * The contest's span on the timeline as of `nowMs`, the server's clock: from
 * its start to its close (its end moved by its pauses and its latest
 * start), a pause still going counted until now, as the server's window is.
 */
export function contestSpan(
  contest: {
    start_time: string;
    timeline: {
      ends_at: string;
      closes_at?: string;
      paused_since?: string | null;
    };
  },
  nowMs: number,
): { start: string; end: string } {
  const { ends_at, closes_at, paused_since } = contest.timeline;
  const pausedMs = paused_since ? Math.max(0, nowMs - ms(paused_since)) : 0;
  return {
    start: contest.start_time,
    end: new Date(ms(closes_at ?? ends_at) + pausedMs).toISOString(),
  };
}

/**
 * One timeline page as rows, with the contest's start and end placed where
 * they fall. A moment belongs to the page holding the first entry at or after
 * it (the last page when none is): it shows here when the entry before this
 * page (`previousAt`) is earlier than it and an entry here, or the end of the
 * timeline, comes at or after it.
 */
export function pageRows(
  entries: readonly ApiEntry[],
  users: readonly number[],
  page: { previousAt: string | null; last: boolean },
  contest: { start: string; end: string } | null,
): TimelineRow[] {
  const rows: TimelineRow[] = entries.map((entry) => ({
    kind: 'entry',
    entry,
    at: ms(entry.at),
    person: entry.user_id === users[1] ? 1 : 0,
  }));
  if (!contest) return rows;
  const previous = page.previousAt === null ? null : ms(page.previousAt);
  for (const marker of ['start', 'end'] as const) {
    const at = ms(contest[marker]);
    if (previous !== null && previous >= at) continue;
    const index = rows.findIndex((r) => r.kind === 'entry' && r.at >= at);
    if (index === -1 && !page.last) continue;
    const row: TimelineRow = { kind: 'marker', marker, at };
    if (index === -1) rows.push(row);
    else rows.splice(index, 0, row);
  }
  return rows;
}

/** Where an entry happened, if it says. */
export function addressOf(entry: ApiEntry): string | null {
  return entry.type === 'question' ? null : (entry.client_addr ?? null);
}

/** The session an entry came from, if it says. */
export function sessionOf(entry: ApiEntry): number | null {
  return entry.type === 'question' ? null : (entry.session_id ?? null);
}

/** The devices of one or two people, each marked with whose it is. */
export function devicesOf(
  lists: readonly (readonly ActivityDevice[])[],
): Device[] {
  return lists.flatMap((devices, person) =>
    devices.map((d) => ({ ...d, person: person as Person })),
  );
}

/** A key that finds the device an entry came from. */
export function deviceKey(person: Person, sessionId: number | null): string {
  return `${person}:${sessionId ?? 'none'}`;
}

/**
 * `ms` from the contest's start as a signed clock: "+1:05:09", "−0:12:00".
 * What a contest's staff talk in ("an hour into the contest").
 */
export function contestOffset(ms: number): string {
  const sign = ms < 0 ? '−' : '+';
  const total = Math.floor(Math.abs(ms) / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${sign}${h}:${pad(m)}:${pad(s)}`;
}

/** A gap between two moments, to the minute: "4 min", "1 h 05 min". */
export function gapParts(ms: number): { hours: number; minutes: number } {
  const minutes = Math.round(Math.abs(ms) / 60_000);
  return { hours: Math.floor(minutes / 60), minutes: minutes % 60 };
}

/** What a `User-Agent` says the client is. */
export interface ClientSummary {
  kind: 'cli' | 'browser' | 'unknown';
  /** "Chrome", "Firefox", "Safari", "Edge", "broccoli-cli". */
  name: string | null;
  version: string | null;
  /** "Windows", "macOS", "Linux", "Android", "iOS", "ChromeOS". */
  os: string | null;
}

const BROWSERS: [RegExp, string][] = [
  [/Edg(?:e|A|iOS)?\/([\d.]+)/, 'Edge'],
  [/OPR\/([\d.]+)/, 'Opera'],
  [/Firefox\/([\d.]+)/, 'Firefox'],
  [/FxiOS\/([\d.]+)/, 'Firefox'],
  [/CriOS\/([\d.]+)/, 'Chrome'],
  [/Chrome\/([\d.]+)/, 'Chrome'],
  [/Version\/([\d.]+).*Safari\//, 'Safari'],
];

const SYSTEMS: [RegExp, string][] = [
  [/Android/, 'Android'],
  [/iPhone|iPad|iPod/, 'iOS'],
  [/CrOS/, 'ChromeOS'],
  [/Windows/, 'Windows'],
  [/Mac OS X|Macintosh/, 'macOS'],
  [/Linux/, 'Linux'],
];

/** Read `userAgent` well enough to tell two devices apart. */
export function summarizeClient(
  userAgent: string | null | undefined,
): ClientSummary {
  if (!userAgent)
    return { kind: 'unknown', name: null, version: null, os: null };
  const cli = /^broccoli-cli\/([\w.-]+)/.exec(userAgent);
  if (cli) {
    return { kind: 'cli', name: 'broccoli-cli', version: cli[1], os: null };
  }
  const os = SYSTEMS.find(([re]) => re.test(userAgent))?.[1] ?? null;
  for (const [re, name] of BROWSERS) {
    const match = re.exec(userAgent);
    if (match) {
      return {
        kind: 'browser',
        name,
        version: match[1].split('.')[0] ?? null,
        os,
      };
    }
  }
  return { kind: 'unknown', name: null, version: null, os };
}
