import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Clarification } from '@broccoli/web-sdk/clarification';

import { type NoticeRecord, noticesFor, surfaceNotices } from './notices.ts';

const VIEWER = 2;

function clarification(
  id: number,
  extra: Partial<Clarification> = {},
): Clarification {
  return {
    id,
    contest_id: 1,
    author_id: 1,
    author_name: 'judge',
    content: `clarification ${id}`,
    clarification_type: 'announcement',
    recipient_id: null,
    recipient_name: null,
    is_public: true,
    replies: [],
    resolved: false,
    resolved_at: null,
    resolved_by: null,
    resolved_by_name: null,
    created_at: '2026-06-01T10:00:00Z',
    updated_at: '2026-06-01T10:00:00Z',
    ...extra,
  } as Clarification;
}

function reply(id: number, authorId: number) {
  return {
    id,
    author_id: authorId,
    author_name: authorId === VIEWER ? 'alice' : 'judge',
    content: `reply ${id}`,
    is_public: false,
    created_at: '2026-06-01T10:00:00Z',
  };
}

const EMPTY: NoticeRecord = { seen: [], toasted: [] };

test('an announcement posted while the viewer is on another contest page is surfaced', () => {
  // The first poll, on a problem page: nothing posted yet.
  const before = surfaceNotices(noticesFor([], VIEWER), null, false);
  assert.deepEqual(before.unseen, []);
  assert.deepEqual(before.toast, []);

  // A later poll carries an announcement.
  const after = surfaceNotices(
    noticesFor([clarification(7, { content: 'Problem C is fixed' })], VIEWER),
    before.record,
    false,
  );
  assert.deepEqual(
    after.toast.map((n) => [n.kind, n.content]),
    [['announcement', 'Problem C is fixed']],
  );
  assert.equal(after.unseen.length, 1, 'the Q&A badge counts it');

  // The next poll toasts it no more, and the badge stays until Q&A is open.
  const again = surfaceNotices(
    noticesFor([clarification(7)], VIEWER),
    after.record,
    false,
  );
  assert.deepEqual(again.toast, []);
  assert.equal(again.unseen.length, 1);
});

test('on a first visit what is already there is counted, not toasted, and what comes after is toasted', () => {
  // No record in this browser: the first poll finds two older notices.
  const first = surfaceNotices(
    noticesFor([clarification(1), clarification(2)], VIEWER),
    null,
    false,
  );
  assert.deepEqual(first.toast, []);
  assert.equal(first.unseen.length, 2, 'the Q&A badge counts them');

  // An announcement posted after that is toasted, alone.
  const later = surfaceNotices(
    noticesFor([clarification(1), clarification(2), clarification(3)], VIEWER),
    first.record,
    false,
  );
  assert.deepEqual(
    later.toast.map((n) => n.clarificationId),
    [3],
  );
  assert.equal(later.unseen.length, 3);
});

test('opening the Q&A page sees everything it shows, without a toast', () => {
  const notices = noticesFor([clarification(7)], VIEWER);
  const onQa = surfaceNotices(notices, EMPTY, true);
  assert.deepEqual(onQa.toast, []);
  assert.deepEqual(onQa.unseen, []);
  const elsewhere = surfaceNotices(notices, onQa.record, false);
  assert.deepEqual(elsewhere.unseen, []);
  assert.deepEqual(elsewhere.toast, []);
});

test('an answer to the viewer’s own question and a message to them are notices; their own words are not', () => {
  const own = clarification(3, {
    author_id: VIEWER,
    clarification_type: 'question',
    is_public: false,
    replies: [reply(30, VIEWER), reply(31, 1)],
  });
  const direct = clarification(4, {
    clarification_type: 'direct_message',
    recipient_id: VIEWER,
    is_public: false,
  });
  const someoneElses = clarification(5, {
    author_id: 9,
    clarification_type: 'question',
    replies: [reply(50, 1)],
  });
  const ownAnnouncement = clarification(6, { author_id: VIEWER });
  const kinds = noticesFor(
    [own, direct, someoneElses, ownAnnouncement],
    VIEWER,
  ).map((n) => [n.kind, n.clarificationId]);
  assert.deepEqual(kinds, [
    ['reply', 3],
    ['directMessage', 4],
  ]);
});

test('a guest gets announcements only', () => {
  const direct = clarification(4, {
    clarification_type: 'direct_message',
    recipient_id: VIEWER,
  });
  assert.deepEqual(
    noticesFor([clarification(1), direct], null).map((n) => n.kind),
    ['announcement'],
  );
});

test('an answer published to everyone is a notice for contestants, not for staff', () => {
  const published = clarification(8, {
    author_id: 9,
    clarification_type: 'question',
    is_public: true,
    replies: [{ ...reply(80, 1), is_public: true }, reply(81, 1)],
  });
  assert.deepEqual(
    noticesFor([published], VIEWER).map((n) => [n.kind, n.key]),
    [['publicAnswer', 'public:80']],
  );
  assert.deepEqual(noticesFor([published], VIEWER, true), []);
});

test('one answer sent to several questions notifies each asker once, not again as a published answer', () => {
  // The judges answered the viewer's question and another's with one
  // answer, published under the other's (the earliest) question.
  const answer = {
    content: 'Yes, n can be 1.',
    created_at: '2026-06-01T10:05:00Z',
  };
  const earliest = clarification(8, {
    author_id: 9,
    clarification_type: 'question',
    is_public: true,
    replies: [{ ...reply(80, 1), ...answer, is_public: true }],
  });
  const mine = clarification(9, {
    author_id: VIEWER,
    clarification_type: 'question',
    is_public: false,
    replies: [{ ...reply(90, 1), ...answer }],
  });
  assert.deepEqual(
    noticesFor([earliest, mine], VIEWER).map((n) => n.key),
    ['reply:90'],
  );
});
