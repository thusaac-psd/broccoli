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

/** What the viewer has been shown, per contest. */
export interface NoticeRecord {
  /** Keys the Q&A page has shown. */
  seen: string[];
  /** Keys a toast has announced. */
  toasted: string[];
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
 * What to show of `notices` given what `record` says was shown: the ones the
 * Q&A page has not shown (the badge), and the ones no toast has announced
 * yet (each is toasted once). On the Q&A page everything is shown there, so
 * it is all seen and nothing is toasted. A `null` record is a first visit
 * in this browser: what is already there is counted on the badge but not
 * toasted, so only what arrives afterwards is. `record` comes back updated,
 * and keeps only keys still in `notices`.
 */
export function surfaceNotices(
  notices: readonly ClarificationNotice[],
  record: NoticeRecord | null,
  onQaPage: boolean,
): {
  unseen: ClarificationNotice[];
  toast: ClarificationNotice[];
  record: NoticeRecord;
} {
  const keys = notices.map((n) => n.key);
  if (onQaPage) {
    return {
      unseen: [],
      toast: [],
      record: { seen: keys, toasted: keys },
    };
  }
  const seen = new Set(record?.seen);
  const toasted = new Set(record?.toasted);
  const unseen = notices.filter((n) => !seen.has(n.key));
  const toast =
    record === null ? [] : unseen.filter((n) => !toasted.has(n.key));
  return {
    unseen,
    toast,
    record: {
      seen: keys.filter((k) => seen.has(k)),
      // Every unseen notice has been toasted once this answer is shown.
      toasted: keys.filter((k) => !seen.has(k)),
    },
  };
}
