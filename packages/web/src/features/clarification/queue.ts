import { API_LIMITS } from '@broccoli/web-sdk/api';
import type { Clarification } from '@broccoli/web-sdk/clarification';

/**
 * How a judge slices a contest's clarifications. `open` is the queue: the
 * questions and answered messages waiting on a judge.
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
 * Whether a thread waits on a judge: it is not resolved and nobody but its
 * asker has written in it last, so a follow-up from the asker puts an
 * answered question back in the queue. A direct message waits once its
 * recipient has written back. The staff alerts count by the same rule
 * (`services::waiting_questions` on the server).
 */
export function needsAnswer(c: Clarification): boolean {
  if (c.clarification_type === 'announcement' || c.resolved) return false;
  const last = c.replies.at(-1);
  if (!last) return c.clarification_type === 'question';
  return isAskerReply(c, last);
}

/** The contestant in a thread: who asked it, or whom the message was sent to. */
function askerId(c: Clarification): number | null {
  const id =
    c.clarification_type === 'direct_message' ? c.recipient_id : c.author_id;
  return id ?? null;
}

/**
 * Whether `r` is the contestant's own reply in `c`, not a judge's. A thread
 * of another contestant comes without their id, on the thread and on their
 * replies alike, so a missing id on both is that contestant.
 */
export function isAskerReply(
  c: Clarification,
  r: Clarification['replies'][number],
): boolean {
  return (r.author_id ?? null) === askerId(c);
}

/**
 * Whether anything `c` shows this reader answers it: the replies they are
 * shown hold one that is not the asker's.
 */
export function showsAnswer(c: Clarification): boolean {
  return c.replies.some((r) => !isAskerReply(c, r));
}

/**
 * Since when the asker has waited: their question, or their first word
 * after a judge's last (an answer, or the message a judge sent them).
 */
export function waitingSince(c: Clarification): string {
  let since = c.created_at;
  // A message is the judges' first word: its recipient waits since they
  // wrote back.
  let answered = c.clarification_type === 'direct_message';
  for (const r of c.replies) {
    if (!isAskerReply(c, r)) answered = true;
    else if (answered) {
      since = r.created_at;
      answered = false;
    }
  }
  return since;
}

/**
 * Pinned announcements before everything else, the most recently pinned
 * first; 0 between two threads neither or both unpinned at the same time.
 */
export function byPin(
  a: Pick<Clarification, 'pinned_at'>,
  b: Pick<Clarification, 'pinned_at'>,
): number {
  const at = (c: Pick<Clarification, 'pinned_at'>) =>
    c.pinned_at != null ? Date.parse(c.pinned_at) : -Infinity;
  const diff = at(b) - at(a);
  return Number.isNaN(diff) ? 0 : diff;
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

/** Whether `query` appears in the thread's text or its asker's username or team name. */
export function matchesSearch(c: Clarification, query: string): boolean {
  const term = query.trim().toLocaleLowerCase();
  if (!term) return true;
  const has = (text: string | null | undefined) =>
    !!text && text.toLocaleLowerCase().includes(term);
  return (
    has(c.content) ||
    has(c.author_name) ||
    has(c.author_display_name) ||
    has(c.recipient_name) ||
    has(c.recipient_display_name) ||
    c.replies.some((r) => has(r.content))
  );
}

/**
 * The threads a judge's view shows, in the order to work them: the queue
 * longest-waiting first, so nobody is starved, and every other view pinned
 * announcements first, as contestants see them, then latest activity first.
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
      byPin(a, b) ||
      Date.parse(lastActivity(b)) - Date.parse(lastActivity(a)) ||
      b.id - a.id,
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
 * plus their own threads, pinned announcements first, then latest first.
 */
export function clarificationsFor(
  clarifications: readonly Clarification[],
  problem: ProblemFilter,
): Clarification[] {
  return clarifications
    .filter((c) => inProblem(c, problem))
    .sort(
      (a, b) =>
        byPin(a, b) ||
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

// Words too common in a question to say what it is about.
const STOP_WORDS = new Set([
  'a',
  'an',
  'and',
  'are',
  'be',
  'can',
  'do',
  'does',
  'for',
  'how',
  'i',
  'if',
  'in',
  'is',
  'it',
  'my',
  'of',
  'on',
  'or',
  'problem',
  'the',
  'this',
  'that',
  'to',
  'we',
  'what',
  'when',
  'with',
  'you',
]);

/**
 * The words of `text` that say what it is about, lowercased: every word of
 * two letters or more but the most common ones, and every pair of
 * neighbouring characters in Chinese, which has no spaces between words.
 */
export function searchTerms(text: string): Set<string> {
  const terms = new Set<string>();
  const spaced = text
    .toLocaleLowerCase()
    .replace(/(\p{Script=Han}+)/gu, ' $1 ');
  for (const word of spaced.split(/[^\p{L}\p{N}]+/u)) {
    if (/\p{Script=Han}/u.test(word)) {
      if (word.length === 1) terms.add(word);
      for (let i = 0; i + 1 < word.length; i++) terms.add(word.slice(i, i + 2));
    } else if (word.length >= 2 && !STOP_WORDS.has(word)) {
      terms.add(word);
    }
  }
  return terms;
}

/**
 * `items` with those sharing the most words with `query` first, keeping
 * their order otherwise; in their order when `query` says nothing yet.
 */
export function rankByRelevance<T>(
  items: readonly T[],
  query: string,
  textOf: (item: T) => string,
): T[] {
  const wanted = searchTerms(query);
  if (wanted.size === 0) return [...items];
  return items
    .map((item, at) => {
      const own = searchTerms(textOf(item));
      let score = 0;
      for (const term of wanted) if (own.has(term)) score += 1;
      return { item, at, score };
    })
    .sort((a, b) => b.score - a.score || a.at - b.at)
    .map(({ item }) => item);
}

/**
 * Which replies of a long thread to show folded: the first, which usually
 * holds the answer, and the latest `tail`, with how many are folded between
 * them. A thread short enough shows whole.
 */
export function foldReplies<T>(
  replies: readonly T[],
  tail = 3,
): { head: T[]; folded: number; rest: T[] } {
  if (replies.length <= tail + 2) {
    return { head: [...replies], folded: 0, rest: [] };
  }
  return {
    head: replies.slice(0, 1),
    folded: replies.length - 1 - tail,
    rest: replies.slice(-tail),
  };
}

/**
 * How a contestant slices a contest's Q&A: everything, the announcements,
 * their own threads (their questions and what the judges sent them), and
 * the threads of others the judges published to everyone.
 */
export type ContestantView = 'all' | 'announcements' | 'mine' | 'everyone';

export const CONTESTANT_VIEWS: readonly ContestantView[] = [
  'all',
  'announcements',
  'mine',
  'everyone',
];

export function parseContestantView(value: string | null): ContestantView {
  return CONTESTANT_VIEWS.find((view) => view === value) ?? 'all';
}

export function inContestantView(
  c: Clarification,
  view: ContestantView,
  viewerId: number,
): boolean {
  switch (view) {
    case 'all':
      return true;
    case 'announcements':
      return c.clarification_type === 'announcement';
    case 'mine':
      return c.clarification_type !== 'announcement' && askerId(c) === viewerId;
    case 'everyone':
      return c.clarification_type !== 'announcement' && askerId(c) !== viewerId;
    default:
      return view satisfies never;
  }
}

/** The threads a contestant's view lists, latest activity first. */
export function contestantList(
  clarifications: readonly Clarification[],
  viewerId: number,
  view: ContestantView,
  problem: ProblemFilter,
  search: string,
): Clarification[] {
  return clarificationsFor(clarifications, problem).filter(
    (c) => inContestantView(c, view, viewerId) && matchesSearch(c, search),
  );
}

/** How many threads each of a contestant's views holds. */
export function contestantCounts(
  clarifications: readonly Clarification[],
  viewerId: number,
  problem: ProblemFilter,
): Record<ContestantView, number> {
  const counts: Record<ContestantView, number> = {
    all: 0,
    announcements: 0,
    mine: 0,
    everyone: 0,
  };
  for (const c of clarifications) {
    if (!inProblem(c, problem)) continue;
    for (const view of CONTESTANT_VIEWS) {
      if (inContestantView(c, view, viewerId)) counts[view] += 1;
    }
  }
  return counts;
}

/**
 * How long a judge's claim on a question holds without activity. A judge
 * who closed the desk mid-answer leaves the claim behind, and past this the
 * question shows as free again. A judge still drafting renews the claim
 * (`claimNeedsRenewal`), so it never lapses under them.
 */
export const CLAIM_LAPSE_MS = API_LIMITS.claimLapseSecs * 1000;

/** Who holds a live claim on `c` at `nowMs`, or null when none does. */
export function liveClaimant(
  c: Pick<Clarification, 'claimed_by' | 'claimed_at'>,
  nowMs: number,
): number | null {
  if (c.claimed_by == null) return null;
  if (c.claimed_at == null) return c.claimed_by;
  const at = Date.parse(c.claimed_at);
  return Number.isNaN(at) || nowMs - at < CLAIM_LAPSE_MS ? c.claimed_by : null;
}

/**
 * Whether `viewerId`'s own claim on `c` is old enough that drafting should
 * renew it: past half the lapse, so it is renewed well before it lapses.
 */
export function claimNeedsRenewal(
  c: Pick<Clarification, 'claimed_by' | 'claimed_at'>,
  viewerId: number,
  nowMs: number,
): boolean {
  if (c.claimed_by !== viewerId || c.claimed_at == null) return false;
  const at = Date.parse(c.claimed_at);
  return !Number.isNaN(at) && nowMs - at >= CLAIM_LAPSE_MS / 2;
}
