import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Clarification } from '@broccoli/web-sdk/clarification';

import {
  deskList,
  minutesSince,
  needsAnswer,
  nextAfter,
  parseProblemFilter,
  publishedAbout,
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

test('an asker adding detail before any answer keeps their place in the queue', () => {
  const c = question(3, {
    replies: [reply(1, ASKER, '2026-06-01T10:09:00Z')],
  });
  assert.equal(waitingSince(c), c.created_at);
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
