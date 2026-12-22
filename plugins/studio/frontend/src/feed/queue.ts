// The run ticker's queue: which runs stay on screen, and for how long. A run
// stays a while after each change it shows (submitted, then judged), longer
// when it is a first solve, and longest while it is still being judged, so a
// result is seen before a burst of other runs pushes it off. The rules are the
// same for every contest: a run that solves its problem, or that raises its
// team's best score on it, is a good one; a first solve is the best one.
//
// The queue is a function of the feed and the time alone: it replays the
// feed's submit and judged times in order, so every page reading the same
// feed at the same time draws the same rows, however long it has been open.

import type { FeedRun, RunFeed } from './types.ts';

/** The ticker's rules, in one place. */
export const QUEUE = {
  /** Rows on screen. */
  rows: 8,
  /** Of them, the most that may be runs still being judged. */
  judging: 4,
  /** How long a judged run stays after its result shows. */
  judgedMs: 60_000,
  /** How long a first solve stays after its result shows. */
  firstMs: 120_000,
  /** The longest a run stays while it is still being judged. */
  judgingMs: 300_000,
} as const;

/** What a run on the ticker shows, which decides how long it stays. */
export type QueueKind = 'judging' | 'judged' | 'good' | 'first';

export interface QueueEntry {
  run: FeedRun;
  kind: QueueKind;
  /** Server time, epoch milliseconds, when it began to show what it shows. */
  since: number;
}

function dwell(kind: QueueKind): number {
  switch (kind) {
    case 'judging':
      return QUEUE.judgingMs;
    case 'first':
      return QUEUE.firstMs;
    case 'good':
    case 'judged':
      return QUEUE.judgedMs;
    default:
      return kind satisfies never;
  }
}

/** Which run leaves first when the rows are full: a plain result before a
    good one, before one still being judged; the oldest first among them. A
    first solve and the pinned run are never pushed off. */
const EVICTION: Record<QueueKind, number | null> = {
  judged: 0,
  good: 1,
  judging: 2,
  first: null,
};

const bySubmit = (a: FeedRun, b: FeedRun) =>
  a.submitted_at_ms - b.submitted_at_ms || a.id - b.id;

function resultKind(run: FeedRun, best: number | undefined): QueueKind {
  if (run.first_solve && (run.accepted ?? true)) return 'first';
  if (run.accepted) return 'good';
  if (
    run.accepted === undefined &&
    run.score !== undefined &&
    run.score > (best ?? 0)
  ) {
    return 'good';
  }
  return 'judged';
}

/** Every change the feed's runs show (submitted, then judged), in the
    order they happened. */
function changes(feed: RunFeed): QueueEntry[] {
  const out: QueueEntry[] = [];
  // A team's best score on a problem, from its earlier judged runs.
  const best = new Map<string, number>();
  for (const run of [...feed.runs].sort(bySubmit)) {
    const cell = `${run.user_id}:${run.problem_id}`;
    const before = best.get(cell);
    if (run.status === 'pending') {
      // A run held back by a frozen board says only that it was made: it
      // stays as a judged run does, not as one still being judged.
      const kind = feed.held_back ? 'judged' : 'judging';
      out.push({ run, kind, since: run.submitted_at_ms });
      continue;
    }
    if (run.score !== undefined)
      best.set(cell, Math.max(before ?? 0, run.score));
    const judged = Math.max(
      run.judged_at_ms ?? run.submitted_at_ms,
      run.submitted_at_ms,
    );
    if (judged > run.submitted_at_ms) {
      out.push({ run, kind: 'judging', since: run.submitted_at_ms });
    }
    out.push({ run, kind: resultKind(run, before), since: judged });
  }
  return out.sort((a, b) => a.since - b.since || bySubmit(a.run, b.run));
}

/**
 * The runs on the ticker at `now`, newest first, with `pinned` the run the
 * director keeps on screen while the feed still carries it. Pure, so the
 * rules test at contest pace.
 */
export function onScreen(
  feed: RunFeed,
  now: number,
  pinned: number | null,
): QueueEntry[] {
  const all = changes(feed);
  let entries: QueueEntry[] = [];
  const expire = (at: number) => {
    entries = entries.filter(
      (e) => e.run.id === pinned || at < e.since + dwell(e.kind),
    );
  };

  for (const change of all) {
    if (change.since > now) break;
    expire(change.since);
    const at = entries.findIndex((e) => e.run.id === change.run.id);
    const judging = entries.filter((e) => e.kind === 'judging').length;
    if (at < 0 && change.kind === 'judging' && judging >= QUEUE.judging) {
      // Too many runs are being judged: this one waits for its result.
      continue;
    }
    if (at >= 0) entries[at] = change;
    else entries.push(change);

    // Full rows push off the least worth keeping, for good.
    while (entries.length > QUEUE.rows) {
      let out = -1;
      for (let i = 0; i < entries.length; i++) {
        const e = entries[i]!;
        const rank = EVICTION[e.kind];
        if (rank === null || e.run.id === pinned) continue;
        const o = out >= 0 ? entries[out]! : null;
        const oRank = o ? EVICTION[o.kind]! : Infinity;
        if (rank < oRank || (rank === oRank && o && e.since < o.since)) out = i;
      }
      if (out < 0) break;
      entries.splice(out, 1);
    }
  }
  expire(now);

  if (pinned !== null && !entries.some((e) => e.run.id === pinned)) {
    const last = all.filter((e) => e.run.id === pinned).pop();
    if (last) entries.push(last);
  }

  // First solves and the pinned run are never pushed off above, so they can
  // be more than the rows: the oldest go, never the pinned one.
  entries.sort((a, b) => bySubmit(a.run, b.run));
  let over = entries.length - QUEUE.rows;
  return entries
    .filter((e) => {
      if (over <= 0 || e.run.id === pinned) return true;
      over -= 1;
      return false;
    })
    .reverse();
}
