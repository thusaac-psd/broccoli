import type { Clarification } from '@broccoli/web-sdk/clarification';

import { isAskerReply } from './queue.ts';

/**
 * Something in a contest's clarifications addressed to the viewer, which they
 * must not miss on whatever page of the contest they are: an announcement, a
 * message the organizers sent them, an answer to a question they asked, or
 * an answer the judges published to everyone.
 */
export interface ClarificationNotice {
  /** Stable across polls, so the viewer is told about it once. */
  key: string;
  kind: 'announcement' | 'directMessage' | 'reply' | 'publicAnswer';
  clarificationId: number;
  content: string;
}

/**
 * What the viewer has been shown, per contest. Both lists only grow, so the
 * records of two tabs merge into one that holds what either showed.
 */
export interface NoticeRecord {
  /** Keys the Q&A page has listed or opened. */
  seen: string[];
  /** Keys they were told of: toasted, or in a popup they dismissed. */
  told: string[];
}

/** Keys to add to a record. */
export type NoticeUpdate = Partial<NoticeRecord>;

/** `record` with `update`'s keys; `record` itself when it has them all. */
export function mergeNoticeRecord(
  record: NoticeRecord | null,
  { seen = [], told = [] }: NoticeUpdate,
): NoticeRecord {
  const base = record ?? { seen: [], told: [] };
  const next = {
    seen: [...new Set([...base.seen, ...seen])],
    told: [...new Set([...base.told, ...told])],
  };
  return record &&
    next.seen.length === record.seen.length &&
    next.told.length === record.told.length
    ? record
    : next;
}

/**
 * The notices in `clarifications` for the viewer `viewerId` (`null` for a
 * guest, who is addressed only by announcements), in list order. Nothing the
 * viewer wrote is a notice, and staff, who publish the answers, are not told
 * about published answers.
 */
export function noticesFor(
  clarifications: readonly Clarification[],
  viewerId: number | null,
  isStaff = false,
): ClarificationNotice[] {
  const notices: ClarificationNotice[] = [];
  // One answer to several questions reaches each asker under their own
  // question, and is published once under the earliest: the published copy
  // is the same words at the same instant, so it is not told twice.
  const answeredMine = new Set<string>();
  if (viewerId !== null) {
    for (const c of clarifications) {
      if (c.clarification_type !== 'question' || c.author_id !== viewerId) {
        continue;
      }
      for (const r of c.replies)
        answeredMine.add(`${r.created_at}|${r.content}`);
    }
  }
  for (const c of clarifications) {
    const fromViewer = viewerId !== null && c.author_id === viewerId;
    if (c.clarification_type === 'announcement' && !fromViewer) {
      notices.push({
        key: `announcement:${c.id}`,
        kind: 'announcement',
        clarificationId: c.id,
        content: c.content,
      });
      continue;
    }
    if (viewerId === null) continue;
    const toViewer =
      c.clarification_type === 'direct_message' && c.recipient_id === viewerId;
    if (toViewer && !fromViewer) {
      notices.push({
        key: `message:${c.id}`,
        kind: 'directMessage',
        clarificationId: c.id,
        content: c.content,
      });
    }
    if (!fromViewer && !toViewer) {
      if (isStaff || c.clarification_type === 'announcement' || !c.is_public) {
        continue;
      }
      for (const r of c.replies) {
        if (!r.is_public || r.author_id === viewerId) continue;
        if (isAskerReply(c, r)) continue;
        if (answeredMine.has(`${r.created_at}|${r.content}`)) continue;
        notices.push({
          key: `public:${r.id}`,
          kind: 'publicAnswer',
          clarificationId: c.id,
          content: r.content,
        });
      }
      continue;
    }
    for (const r of c.replies) {
      if (r.author_id === viewerId) continue;
      notices.push({
        key: `reply:${r.id}`,
        kind: 'reply',
        clarificationId: c.id,
        content: r.content,
      });
    }
  }
  return notices;
}

/**
 * What to show of `notices` given what `record` says was shown:
 *
 * - `unseen`: the ones the Q&A page has not shown (the badge).
 * - `popup`: the announcements to pop up, on any page, until dismissed.
 * - `toast`: the others not told yet. The Q&A page puts a dot on each
 *   thread it lists, so there they wait, and are toasted on leaving it only
 *   if it never showed them.
 *
 * A `null` record is a first visit in this browser: what is already there is
 * counted on the badge (or, on the Q&A page, taken as shown there) but not
 * told, so only what arrives afterwards is. `update` is what the record
 * gains at once; a popup's keys join it when it is dismissed.
 */
export function surfaceNotices(
  notices: readonly ClarificationNotice[],
  record: NoticeRecord | null,
  onQaPage: boolean,
): {
  unseen: ClarificationNotice[];
  popup: ClarificationNotice[];
  toast: ClarificationNotice[];
  update: NoticeUpdate;
} {
  if (record === null) {
    const told = notices.map((n) => n.key);
    return {
      unseen: onQaPage ? [] : [...notices],
      popup: [],
      toast: [],
      update: { told, seen: onQaPage ? told : [] },
    };
  }
  const seen = new Set(record.seen);
  const told = new Set(record.told);
  const unseen = notices.filter((n) => !seen.has(n.key));
  const untold = unseen.filter((n) => !told.has(n.key));
  const toast = onQaPage ? [] : untold.filter((n) => n.kind !== 'announcement');
  return {
    unseen,
    popup: untold.filter((n) => n.kind === 'announcement'),
    toast,
    update: { told: toast.map((n) => n.key) },
  };
}

/**
 * The keys of `notices` the Q&A page shows by having the threads `shown` on
 * screen, listed or open, that `record` does not have as seen yet. An
 * announcement still in its popup is not one: it is seen once dismissed.
 */
export function newlySeen(
  notices: readonly ClarificationNotice[],
  record: NoticeRecord,
  shown: ReadonlySet<number>,
): string[] {
  const seen = new Set(record.seen);
  const told = new Set(record.told);
  return notices
    .filter(
      (n) =>
        shown.has(n.clarificationId) &&
        !seen.has(n.key) &&
        (n.kind !== 'announcement' || told.has(n.key)),
    )
    .map((n) => n.key);
}
