import type { ApiSchemas } from '@broccoli/web-sdk/api';

/**
 * The integrity review's timeline, worked out from one or two contestants'
 * activity: their sign-in sessions as devices, every event, submission and
 * question merged in time order around the contest's start and end, and what
 * two contestants have in common. Pure, so it is tested without a browser.
 */

export type ContestantActivity = ApiSchemas['ContestantActivity'];
export type ActivityEvent = ApiSchemas['ActivityEvent'];
export type ActivitySubmission = ApiSchemas['ActivitySubmission'];
export type ActivityQuestion = ApiSchemas['ActivityQuestion'];
export type ActivityFlag = ApiSchemas['Flag'];

/** Which of the (at most two) contestants on the page an entry is about. */
export type Person = 0 | 1;

export type TimelineEntry =
  | { type: 'event'; at: number; person: Person; event: ActivityEvent }
  | {
      type: 'submission';
      at: number;
      person: Person;
      submission: ActivitySubmission;
    }
  | { type: 'question'; at: number; person: Person; question: ActivityQuestion }
  | { type: 'marker'; at: number; marker: 'start' | 'end' };

export type EntryFilter = 'access' | 'submissions' | 'questions';

/** A sign-in session as the page shows it: one device or client. */
export interface Device {
  /** The session id, or `null` for activity no session is recorded for. */
  sessionId: number | null;
  person: Person;
  /** 1-based, in the order the person's sessions were first seen. */
  number: number;
  via: ActivityEvent['via'];
  userAgent: string | null;
  signedInAt: number | null;
  ended: { at: number; how: 'signed_out' | 'session_revoked' } | null;
  /** Every address the session was seen at, first seen first. */
  addresses: string[];
  submissions: number;
  firstSeen: number;
  lastSeen: number;
}

const ms = (iso: string) => new Date(iso).getTime();

/** The devices (sign-in sessions) of `activity`, in the order first seen. */
export function devicesOf(
  activity: ContestantActivity,
  person: Person,
): Device[] {
  const byId = new Map<number | null, Device>();
  const touch = (
    sessionId: number | null,
    at: number,
    addr: string | null | undefined,
  ) => {
    let device = byId.get(sessionId);
    if (!device) {
      device = {
        sessionId,
        person,
        number: 0,
        via: null,
        userAgent: null,
        signedInAt: null,
        ended: null,
        addresses: [],
        submissions: 0,
        firstSeen: at,
        lastSeen: at,
      };
      byId.set(sessionId, device);
    }
    device.firstSeen = Math.min(device.firstSeen, at);
    device.lastSeen = Math.max(device.lastSeen, at);
    if (addr && !device.addresses.includes(addr)) device.addresses.push(addr);
    return device;
  };

  for (const event of activity.events) {
    // A failed sign-in belongs to no session: it is shown on its own.
    if (event.session_id == null) continue;
    const at = ms(event.at);
    const device = touch(event.session_id, at, event.client_addr);
    switch (event.kind) {
      case 'signed_in':
        device.signedInAt = at;
        device.via = event.via ?? null;
        device.userAgent = event.user_agent ?? device.userAgent;
        break;
      case 'signed_out':
      case 'session_revoked':
        device.ended = { at, how: event.kind };
        break;
      case 'address_changed':
        device.userAgent ??= event.user_agent ?? null;
        break;
      case 'sign_in_failed':
        break;
      default:
        event.kind satisfies never;
    }
  }
  for (const submission of activity.submissions) {
    const device = touch(
      submission.session_id ?? null,
      ms(submission.at),
      submission.client_addr,
    );
    device.submissions += 1;
  }

  const devices = [...byId.values()].sort((a, b) => a.firstSeen - b.firstSeen);
  devices.forEach((device, i) => {
    device.number = i + 1;
  });
  return devices;
}

const TYPE_ORDER: Record<TimelineEntry['type'], number> = {
  marker: 0,
  event: 1,
  question: 2,
  submission: 3,
};

/**
 * Every entry of `people` (one or two contestants) and the contest's start
 * and end, oldest first. Entries at the same moment keep a stable order:
 * markers, then sign-in events, questions, submissions, then by person.
 */
export function mergeTimeline(
  people: readonly ContestantActivity[],
  contest: { start: string; end: string } | null,
): TimelineEntry[] {
  const entries: TimelineEntry[] = [];
  people.forEach((activity, index) => {
    const person = index as Person;
    for (const event of activity.events) {
      entries.push({ type: 'event', at: ms(event.at), person, event });
    }
    for (const submission of activity.submissions) {
      entries.push({
        type: 'submission',
        at: ms(submission.at),
        person,
        submission,
      });
    }
    for (const question of activity.questions) {
      entries.push({ type: 'question', at: ms(question.at), person, question });
    }
  });
  if (contest) {
    entries.push({ type: 'marker', at: ms(contest.start), marker: 'start' });
    entries.push({ type: 'marker', at: ms(contest.end), marker: 'end' });
  }
  const personOf = (e: TimelineEntry) => (e.type === 'marker' ? -1 : e.person);
  return entries.sort(
    (a, b) =>
      a.at - b.at ||
      TYPE_ORDER[a.type] - TYPE_ORDER[b.type] ||
      personOf(a) - personOf(b),
  );
}

/** The filter an entry is shown under; markers always show. */
export function filterOf(entry: TimelineEntry): EntryFilter | null {
  switch (entry.type) {
    case 'event':
      return 'access';
    case 'submission':
      return 'submissions';
    case 'question':
      return 'questions';
    case 'marker':
      return null;
    default:
      return entry satisfies never;
  }
}

/** The address an entry was seen at, if it has one. */
export function addressOf(entry: TimelineEntry): string | null {
  switch (entry.type) {
    case 'event':
      return entry.event.client_addr ?? null;
    case 'submission':
      return entry.submission.client_addr ?? null;
    case 'question':
    case 'marker':
      return null;
    default:
      return entry satisfies never;
  }
}

/** The session an entry belongs to, if it belongs to one. */
export function sessionOf(entry: TimelineEntry): number | null {
  switch (entry.type) {
    case 'event':
      return entry.event.session_id ?? null;
    case 'submission':
      return entry.submission.session_id ?? null;
    case 'question':
    case 'marker':
      return null;
    default:
      return entry satisfies never;
  }
}

/**
 * The entries `filters` shows, narrowed to one address when `address` is
 * set. The contest's start and end always show, so the reader keeps their
 * bearings.
 */
export function visibleEntries(
  entries: readonly TimelineEntry[],
  filters: ReadonlySet<EntryFilter>,
  address: string | null,
): TimelineEntry[] {
  return entries.filter((entry) => {
    const filter = filterOf(entry);
    if (filter === null) return true;
    if (!filters.has(filter)) return false;
    return address === null || addressOf(entry) === address;
  });
}

/** Every address `activity` was seen at, first seen first. */
export function addressesOf(activity: ContestantActivity): string[] {
  const seen = new Set<string>();
  const timed: { at: number; addr: string }[] = [];
  for (const e of activity.events) {
    if (e.client_addr) timed.push({ at: ms(e.at), addr: e.client_addr });
  }
  for (const s of activity.submissions) {
    if (s.client_addr) timed.push({ at: ms(s.at), addr: s.client_addr });
  }
  timed.sort((a, b) => a.at - b.at);
  for (const { addr } of timed) seen.add(addr);
  return [...seen];
}

/** The addresses both contestants were seen at. */
export function commonAddresses(
  a: ContestantActivity,
  b: ContestantActivity,
): string[] {
  const theirs = new Set(addressesOf(b));
  return addressesOf(a).filter((addr) => theirs.has(addr));
}

/** A problem both contestants solved, and when each first did. */
export interface SharedSolve {
  problemId: number;
  label: string | null;
  title: string;
  at: [number, number];
  /** Milliseconds between the two first accepted submissions. */
  gap: number;
}

function firstAccepted(activity: ContestantActivity) {
  const first = new Map<number, ActivitySubmission>();
  for (const s of activity.submissions) {
    if (s.verdict !== 'Accepted') continue;
    const known = first.get(s.problem_id);
    if (!known || ms(s.at) < ms(known.at)) first.set(s.problem_id, s);
  }
  return first;
}

/**
 * The problems both contestants got accepted, closest in time first: two
 * solutions minutes apart are what a similarity report asks about.
 */
export function sharedSolves(
  a: ContestantActivity,
  b: ContestantActivity,
): SharedSolve[] {
  const theirs = firstAccepted(b);
  const solves: SharedSolve[] = [];
  for (const [problemId, mine] of firstAccepted(a)) {
    const other = theirs.get(problemId);
    if (!other) continue;
    const at: [number, number] = [ms(mine.at), ms(other.at)];
    solves.push({
      problemId,
      label: mine.problem_label ?? null,
      title: mine.problem_title,
      at,
      gap: Math.abs(at[0] - at[1]),
    });
  }
  return solves.sort((x, y) => x.gap - y.gap || x.problemId - y.problemId);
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
