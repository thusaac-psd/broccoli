import type { Clarification } from '@broccoli/web-sdk/clarification';

/**
 * How a judge slices a contest's clarifications. `open` is the queue: the
 * questions waiting on a judge.
 */
export type DeskView =
  | 'open'
  | 'answered'
  | 'announcements'
  | 'messages'
  | 'all';

export const DESK_VIEWS: readonly DeskView[] = [
  'open',
  'answered',
  'announcements',
  'messages',
  'all',
];

export function parseDeskView(value: string | null): DeskView {
  return DESK_VIEWS.find((view) => view === value) ?? 'open';
}

/** Which problem a list is narrowed to: every one, the contest in general, or one problem. */
export type ProblemFilter = 'all' | 'general' | number;

export function parseProblemFilter(value: string | null): ProblemFilter {
  if (value === 'general') return 'general';
  const id = Number(value);
  return value && Number.isInteger(id) && id > 0 ? id : 'all';
}

export function problemFilterParam(filter: ProblemFilter): string | null {
  return filter === 'all' ? null : String(filter);
}

/**
 * Whether a question waits on a judge: it is not resolved and nobody but its
 * asker has written in it last, so a follow-up from the asker puts an
 * answered question back in the queue.
 */
export function needsAnswer(c: Clarification): boolean {
  if (c.clarification_type !== 'question' || c.resolved) return false;
  const last = c.replies.at(-1);
  return !last || last.author_id === c.author_id;
}

/**
 * Since when the asker has waited: their question, or their latest
 * follow-up when it came after a judge's answer.
 */
export function waitingSince(c: Clarification): string {
  let since = c.created_at;
  let answered = false;
  for (const r of c.replies) {
    if (r.author_id !== c.author_id) answered = true;
    else if (answered) {
      since = r.created_at;
      answered = false;
    }
  }
  return since;
}

/** The latest thing written in a thread. */
export function lastActivity(c: Clarification): string {
  return c.replies.at(-1)?.created_at ?? c.created_at;
}

export function inView(c: Clarification, view: DeskView): boolean {
  switch (view) {
    case 'open':
      return needsAnswer(c);
    case 'answered':
      return c.clarification_type === 'question' && !needsAnswer(c);
    case 'announcements':
      return c.clarification_type === 'announcement';
    case 'messages':
      return c.clarification_type === 'direct_message';
    case 'all':
      return true;
    default:
      return view satisfies never;
  }
}

export function inProblem(c: Clarification, filter: ProblemFilter): boolean {
  if (filter === 'all') return true;
  if (filter === 'general') return c.problem_id == null;
  return c.problem_id === filter;
}

/** Whether `query` appears in the thread's text or its asker's name. */
export function matchesSearch(c: Clarification, query: string): boolean {
  const term = query.trim().toLocaleLowerCase();
  if (!term) return true;
  const has = (text: string | null | undefined) =>
    !!text && text.toLocaleLowerCase().includes(term);
  return (
    has(c.content) ||
    has(c.author_name) ||
    has(c.recipient_name) ||
    c.replies.some((r) => has(r.content))
  );
}

/**
 * The threads a judge's view shows, in the order to work them: the queue
 * longest-waiting first, so nobody is starved, and every other view latest
 * activity first.
 */
export function deskList(
  clarifications: readonly Clarification[],
  view: DeskView,
  problem: ProblemFilter,
  search: string,
): Clarification[] {
  const shown = clarifications.filter(
    (c) => inView(c, view) && inProblem(c, problem) && matchesSearch(c, search),
  );
  if (view === 'open') {
    return shown.sort(
      (a, b) =>
        Date.parse(waitingSince(a)) - Date.parse(waitingSince(b)) ||
        a.id - b.id,
    );
  }
  return shown.sort(
    (a, b) =>
      Date.parse(lastActivity(b)) - Date.parse(lastActivity(a)) || b.id - a.id,
  );
}

/** How many threads each view holds, for the view switcher. */
export function viewCounts(
  clarifications: readonly Clarification[],
  problem: ProblemFilter,
): Record<DeskView, number> {
  const counts: Record<DeskView, number> = {
    open: 0,
    answered: 0,
    announcements: 0,
    messages: 0,
    all: 0,
  };
  for (const c of clarifications) {
    if (!inProblem(c, problem)) continue;
    for (const view of DESK_VIEWS) if (inView(c, view)) counts[view] += 1;
  }
  return counts;
}

/**
 * The thread to show after `answeredId` leaves the list: the one that
 * followed it, else the one before it, else none.
 */
export function nextAfter(
  before: readonly Clarification[],
  answeredId: number,
): number | null {
  const at = before.findIndex((c) => c.id === answeredId);
  if (at === -1) return before[0]?.id ?? null;
  return before[at + 1]?.id ?? before[at - 1]?.id ?? null;
}

/** Whole minutes from `since` to `nowMs`, never negative. */
export function minutesSince(since: string, nowMs: number): number {
  return Math.max(0, Math.floor((nowMs - Date.parse(since)) / 60_000));
}

/**
 * How urgent a wait reads: a question unanswered for five minutes is
 * getting old, fifteen is overdue.
 */
export function waitLevel(minutes: number): 'fresh' | 'aging' | 'overdue' {
  if (minutes >= 15) return 'overdue';
  if (minutes >= 5) return 'aging';
  return 'fresh';
}

/**
 * What a contestant reading problem `problemId` (or the whole contest, with
 * `null`) should know: announcements and answers published to everyone,
 * plus their own threads, latest first.
 */
export function clarificationsFor(
  clarifications: readonly Clarification[],
  problem: ProblemFilter,
): Clarification[] {
  return clarifications
    .filter((c) => inProblem(c, problem))
    .sort(
      (a, b) =>
        Date.parse(lastActivity(b)) - Date.parse(lastActivity(a)) ||
        b.id - a.id,
    );
}

/**
 * The published answers and announcements about `problem`, which a
 * contestant should read before asking about it again.
 */
export function publishedAbout(
  clarifications: readonly Clarification[],
  problem: ProblemFilter,
): Clarification[] {
  return clarificationsFor(clarifications, problem).filter(
    (c) =>
      c.clarification_type === 'announcement' ||
      (c.clarification_type === 'question' &&
        c.is_public &&
        c.replies.some((r) => r.is_public)),
  );
}
