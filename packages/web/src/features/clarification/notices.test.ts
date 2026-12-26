import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Clarification } from '@broccoli/web-sdk/clarification';

import {
  mergeNoticeRecord,
  newlySeen,
  noticesFor,
  surfaceNotices,
} from './notices.ts';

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

const keysOf = (notices: readonly { key: string }[]) =>
  notices.map((n) => n.key);

/** The record after a first visit that found nothing. */
const VISITED = mergeNoticeRecord(null, surfaceNotices([], null, false).update);

const question = (id: number, replies: ReturnType<typeof reply>[]) =>
  clarification(id, {
    author_id: VIEWER,
    clarification_type: 'question',
    is_public: false,
    replies,
  });

test('an announcement pops up on every page until it is dismissed, a reload included', () => {
  const notices = noticesFor([clarification(7)], VIEWER);
  for (const onQaPage of [false, true]) {
    const shown = surfaceNotices(notices, VISITED, onQaPage);
    assert.deepEqual(keysOf(shown.popup), ['announcement:7']);
    assert.deepEqual(shown.toast, []);
    assert.equal(shown.unseen.length, 1, 'the Q&A badge counts it');
    // Nothing is recorded yet, so a reload pops it up again.
    assert.equal(mergeNoticeRecord(VISITED, shown.update), VISITED);
  }
  const dismissed = mergeNoticeRecord(VISITED, { told: ['announcement:7'] });
  const after = surfaceNotices(notices, dismissed, false);
  assert.deepEqual(after.popup, []);
  assert.equal(after.unseen.length, 1, 'the badge stays until Q&A shows it');
});

test('an answer is toasted once, and the badge stays until Q&A shows it', () => {
  const notices = noticesFor([question(3, [reply(31, 1)])], VIEWER);
  const first = surfaceNotices(notices, VISITED, false);
  assert.deepEqual(keysOf(first.toast), ['reply:31']);
  const told = mergeNoticeRecord(VISITED, first.update);
  const again = surfaceNotices(notices, told, false);
  assert.deepEqual(again.toast, []);
  assert.equal(again.unseen.length, 1);
});

test('on a first visit what is already there is counted, not told, and what comes after is', () => {
  const two = [clarification(1), clarification(2)];
  const first = surfaceNotices(noticesFor(two, VIEWER), null, false);
  assert.deepEqual([...first.popup, ...first.toast], []);
  assert.equal(first.unseen.length, 2, 'the Q&A badge counts them');

  const later = surfaceNotices(
    noticesFor([...two, clarification(3)], VIEWER),
    mergeNoticeRecord(null, first.update),
    false,
  );
  assert.deepEqual(keysOf(later.popup), ['announcement:3']);
  assert.equal(later.unseen.length, 3);
});

test('the Q&A page sees only the notices of the threads it shows', () => {
  const notices = noticesFor(
    [question(3, [reply(31, 1)]), question(4, [reply(41, 1)])],
    VIEWER,
  );
  const onQa = surfaceNotices(notices, VISITED, true);
  assert.deepEqual(onQa.toast, [], 'the page puts a dot on it instead');
  const seen = newlySeen(notices, VISITED, new Set([3]));
  assert.deepEqual(seen, ['reply:31']);

  // The thread a filter or an open thread hid is told on leaving the page.
  const left = surfaceNotices(
    notices,
    mergeNoticeRecord(VISITED, { seen }),
    false,
  );
  assert.deepEqual(keysOf(left.unseen), ['reply:41']);
  assert.deepEqual(keysOf(left.toast), ['reply:41']);
});

test('a later answer in a thread already seen is a notice of its own', () => {
  const record = mergeNoticeRecord(VISITED, { seen: ['reply:31'] });
  const notices = noticesFor(
    [question(3, [reply(31, 1), reply(32, 1)])],
    VIEWER,
  );
  const { unseen } = surfaceNotices(notices, record, true);
  assert.deepEqual(keysOf(unseen), ['reply:32']);
});

test('an announcement listed under its own popup is seen once the popup is dismissed', () => {
  const notices = noticesFor([clarification(7)], VIEWER);
  const shown = new Set([7]);
  assert.deepEqual(newlySeen(notices, VISITED, shown), []);
  const dismissed = mergeNoticeRecord(VISITED, { told: ['announcement:7'] });
  assert.deepEqual(newlySeen(notices, dismissed, shown), ['announcement:7']);
});

test('two tabs’ records merge into what either showed', () => {
  const a = { seen: ['reply:1'], told: ['reply:1'] };
  const merged = mergeNoticeRecord(a, { seen: ['reply:2'], told: [] });
  assert.deepEqual(merged, { seen: ['reply:1', 'reply:2'], told: ['reply:1'] });
  assert.equal(mergeNoticeRecord(merged, a), merged, 'nothing new: no write');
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
