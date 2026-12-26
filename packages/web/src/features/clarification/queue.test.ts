import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Clarification } from '@broccoli/web-sdk/clarification';

import {
  CLAIM_LAPSE_MS,
  claimNeedsRenewal,
  contestantList,
  deskList,
  foldReplies,
  isAskerReply,
  liveClaimant,
  minutesSince,
  needsAnswer,
  nextAfter,
  parseProblemFilter,
  publishedAbout,
  rankByRelevance,
  showsAnswer,
  viewCounts,
  waitingSince,
  waitLevel,
} from './queue.ts';

const ASKER = 7;
const JUDGE = 1;

function question(
  id: number,
  extra: Partial<Clarification> = {},
): Clarification {
  return {
    id,
    contest_id: 1,
    author_id: ASKER,
    author_name: 'alice',
    content: `question ${id}`,
    clarification_type: 'question',
    recipient_id: null,
    recipient_name: null,
    is_public: false,
    replies: [],
    resolved: false,
    resolved_at: null,
    resolved_by: null,
    resolved_by_name: null,
    problem_id: null,
    claimed_by: null,
    claimed_by_name: null,
    claimed_at: null,
    pinned_at: null,
    created_at: `2026-06-01T10:${String(id).padStart(2, '0')}:00Z`,
    updated_at: `2026-06-01T10:${String(id).padStart(2, '0')}:00Z`,
    ...extra,
  } as Clarification;
}

function reply(id: number, authorId: number, at: string, isPublic = false) {
  return {
    id,
    author_id: authorId,
    author_name: authorId === JUDGE ? 'judge' : 'alice',
    content: `reply ${id}`,
    is_public: isPublic,
    created_at: at,
  };
}

test('a question waits on a judge until a judge has the last word', () => {
  assert.equal(needsAnswer(question(1)), true);
  const answered = question(2, {
    replies: [reply(1, JUDGE, '2026-06-01T10:05:00Z')],
  });
  assert.equal(needsAnswer(answered), false);
  const followedUp = question(3, {
    replies: [
      reply(1, JUDGE, '2026-06-01T10:05:00Z'),
      reply(2, ASKER, '2026-06-01T10:07:00Z'),
    ],
  });
  assert.equal(needsAnswer(followedUp), true);
  assert.equal(waitingSince(followedUp), '2026-06-01T10:07:00Z');
  assert.equal(needsAnswer(question(4, { resolved: true })), false);
  assert.equal(
    needsAnswer(question(5, { clarification_type: 'announcement' })),
    false,
  );
});

test('a contestant writing back to a judge’s message waits on a judge', () => {
  const message = (...replies: ReturnType<typeof reply>[]) =>
    question(6, {
      author_id: JUDGE,
      recipient_id: ASKER,
      clarification_type: 'direct_message',
      replies,
    });
  const back = reply(1, ASKER, '2026-06-01T10:20:00Z');
  const more = reply(2, ASKER, '2026-06-01T10:21:00Z');
  const judge = reply(3, JUDGE, '2026-06-01T10:22:00Z');
  assert.equal(needsAnswer(message()), false);
  assert.equal(needsAnswer(message(back, more)), true);
  assert.equal(waitingSince(message(back, more)), back.created_at);
  assert.equal(needsAnswer(message(back, more, judge)), false);
  assert.equal(needsAnswer({ ...message(back), resolved: true }), false);
});

test('a public question whose answer was made private again shows no answer', () => {
  const c = question(4, { author_id: null, is_public: true });
  assert.equal(showsAnswer(c), false);
  const answered = {
    ...c,
    replies: [reply(1, JUDGE, '2026-06-01T10:05:00Z', true)],
  };
  assert.equal(showsAnswer(answered), true);
});

test('an asker adding detail before any answer keeps their place in the queue', () => {
  const c = question(3, {
    replies: [reply(1, ASKER, '2026-06-01T10:09:00Z')],
  });
  assert.equal(waitingSince(c), c.created_at);
});

test('a question another contestant asked reads its anonymous asker by the missing id', () => {
  const hidden = (r: ReturnType<typeof reply>) =>
    r.author_id === ASKER ? { ...r, author_id: null, author_name: null } : r;
  const c = question(4, {
    author_id: null,
    author_name: null,
    replies: [
      reply(1, JUDGE, '2026-06-01T10:05:00Z', true),
      reply(2, ASKER, '2026-06-01T10:07:00Z', true),
    ].map(hidden),
  });
  assert.equal(isAskerReply(c, c.replies[0]), false);
  assert.equal(isAskerReply(c, c.replies[1]), true);
  assert.equal(needsAnswer(c), true);
  assert.equal(waitingSince(c), '2026-06-01T10:07:00Z');
  // The id leaving the wire as absent rather than null still reads alike.
  const absent = { ...c, author_id: undefined };
  assert.equal(isAskerReply(absent, c.replies[1]), true);
});

test('the queue serves the longest wait first, other views the latest first', () => {
  const rows = [question(3), question(1), question(2)];
  assert.deepEqual(
    deskList(rows, 'open', 'all', '').map((c) => c.id),
    [1, 2, 3],
  );
  const answered = rows.map((c) => ({
    ...c,
    resolved: true,
  }));
  assert.deepEqual(
    deskList(answered, 'answered', 'all', '').map((c) => c.id),
    [3, 2, 1],
  );
});

test('views narrow by problem and by search across names and replies', () => {
  const rows = [
    question(1, { problem_id: 10 }),
    question(2, { problem_id: 11, author_name: 'bob' }),
    question(3),
  ];
  assert.deepEqual(
    deskList(rows, 'open', 10, '').map((c) => c.id),
    [1],
  );
  assert.deepEqual(
    deskList(rows, 'open', 'general', '').map((c) => c.id),
    [3],
  );
  assert.deepEqual(
    deskList(rows, 'all', 'all', 'BOB').map((c) => c.id),
    [2],
  );
  const counts = viewCounts(rows, 'all');
  assert.equal(counts.open, 3);
  assert.equal(counts.answered, 0);
  assert.equal(counts.all, 3);
});

test('after an answer the desk moves to the next question, else the previous', () => {
  const rows = [question(1), question(2), question(3)];
  assert.equal(nextAfter(rows, 1), 2);
  assert.equal(nextAfter(rows, 3), 2);
  assert.equal(nextAfter([question(1)], 1), null);
});

test('a problem filter in the URL is a positive id, general, or every problem', () => {
  assert.equal(parseProblemFilter('12'), 12);
  assert.equal(parseProblemFilter('general'), 'general');
  assert.equal(parseProblemFilter('-3'), 'all');
  assert.equal(parseProblemFilter('x'), 'all');
  assert.equal(parseProblemFilter(null), 'all');
});

test('waits read fresh, aging after five minutes, overdue after fifteen', () => {
  const since = '2026-06-01T10:00:00Z';
  const at = (min: number) => Date.parse(since) + min * 60_000;
  assert.equal(minutesSince(since, at(4.9)), 4);
  assert.equal(minutesSince(since, at(-1)), 0);
  assert.equal(waitLevel(4), 'fresh');
  assert.equal(waitLevel(5), 'aging');
  assert.equal(waitLevel(15), 'overdue');
});

test('what was published about a problem is its announcements and public answers', () => {
  const rows = [
    question(1, {
      problem_id: 10,
      is_public: true,
      replies: [reply(1, JUDGE, '2026-06-01T10:05:00Z', true)],
    }),
    question(2, { problem_id: 10 }),
    question(3, { problem_id: 10, clarification_type: 'announcement' }),
    question(4, { problem_id: 11, clarification_type: 'announcement' }),
  ];
  assert.deepEqual(
    publishedAbout(rows, 10).map((c) => c.id),
    [1, 3],
  );
});

test('a question ranks published answers sharing its words first, in English and Chinese', () => {
  const items = [
    { id: 1, text: 'Can the output have trailing spaces?' },
    { id: 2, text: 'Is n at most 10^5 or 10^6?' },
    { id: 3, text: '输出末尾可以有空格吗' },
  ];
  const ids = (query: string) =>
    rankByRelevance(items, query, (i) => i.text).map((i) => i.id);
  assert.deepEqual(ids('what is the limit on n, 10^5?'), [2, 1, 3]);
  assert.deepEqual(ids('trailing spaces allowed'), [1, 2, 3]);
  assert.deepEqual(ids('末尾空格'), [3, 1, 2]);
  // Nothing typed yet, or only common words: newest-first order stays.
  assert.deepEqual(ids(''), [1, 2, 3]);
  assert.deepEqual(ids('what is the'), [1, 2, 3]);
});

test('a long thread folds all but its first reply and latest three', () => {
  const replies = Array.from({ length: 9 }, (_, i) => i);
  assert.deepEqual(foldReplies(replies), {
    head: [0],
    folded: 5,
    rest: [6, 7, 8],
  });
  // Folding one or two away saves nothing; the thread shows whole.
  assert.deepEqual(foldReplies([0, 1, 2, 3, 4]).folded, 0);
});

test('a claim holds until it lapses unanswered', () => {
  const at = Date.parse('2026-12-04T12:00:00Z');
  const c = { claimed_by: 7, claimed_at: '2026-12-04T12:00:00Z' };
  assert.equal(liveClaimant(c, at + CLAIM_LAPSE_MS - 1), 7);
  assert.equal(liveClaimant(c, at + CLAIM_LAPSE_MS), null);
  assert.equal(liveClaimant({ claimed_by: null, claimed_at: null }, at), null);
});

test('a judge drafting renews their own claim before it lapses', () => {
  const at = Date.parse('2026-01-01T10:00:00Z');
  const c = { claimed_by: 7, claimed_at: '2026-01-01T10:00:00Z' };
  assert.equal(claimNeedsRenewal(c, 7, at + CLAIM_LAPSE_MS / 2 - 1), false);
  assert.equal(claimNeedsRenewal(c, 7, at + CLAIM_LAPSE_MS / 2), true);
  assert.equal(claimNeedsRenewal(c, 8, at + CLAIM_LAPSE_MS), false);
});

test('pinned announcements list first for contestants, latest pin first', () => {
  const announcement = (id: number, pinnedAt: string | null) =>
    question(id, { clarification_type: 'announcement', pinned_at: pinnedAt });
  const all = [
    announcement(1, '2026-06-01T11:00:00Z'),
    announcement(2, null),
    announcement(3, '2026-06-01T12:00:00Z'),
    question(4, { is_public: true }),
  ];
  assert.deepEqual(
    contestantList(all, ASKER, 'all', 'all', '').map((c) => c.id),
    [3, 1, 4, 2],
  );
  assert.deepEqual(
    contestantList(all, ASKER, 'announcements', 'all', '').map((c) => c.id),
    [3, 1, 2],
  );
});

test('pins order the desk views but not the queue', () => {
  const pinned = question(1, {
    clarification_type: 'announcement',
    pinned_at: '2026-06-01T12:00:00Z',
  });
  const waiting = [question(2), question(3)];
  assert.deepEqual(
    deskList([pinned, ...waiting], 'all', 'all', '').map((c) => c.id),
    [1, 3, 2],
  );
  assert.deepEqual(
    deskList([pinned, ...waiting], 'open', 'all', '').map((c) => c.id),
    [2, 3],
  );
});
