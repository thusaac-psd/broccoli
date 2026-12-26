import assert from 'node:assert/strict';
import { test } from 'node:test';

import { showOf } from '../feed/show-fixture.ts';
import {
  createMoveQueue,
  type Move,
  MOVE_TIMEOUT_MS,
  type Moved,
} from './move-queue.ts';

/** Lets every promise already settled run on. */
const flush = () => new Promise((resolve) => setImmediate(resolve));

function desk() {
  const sent: { kind: Move['kind']; version: number; signal: AbortSignal }[] =
    [];
  const answers: ((moved: Moved) => void)[] = [];
  const queue = createMoveQueue(() => ({
    move: (version, mv, signal) => {
      sent.push({ kind: mv.kind, version, signal });
      return new Promise((resolve) => answers.push(resolve));
    },
    latest: () => showOf({ version: 1 }),
    onShow: () => undefined,
  }));
  return { queue, sent, answers };
}

test('moves go one at a time, each on the show the one before it answered', async () => {
  const { queue, sent, answers } = desk();
  const first = queue({ kind: 'take' });
  const second = queue({ kind: 'undo' });
  await flush();
  assert.equal(sent.length, 1);
  answers[0]!({ show: showOf({ version: 2 }) });
  await first;
  await flush();
  assert.deepEqual(
    sent.map(({ kind, version }) => [kind, version]),
    [
      ['take', 1],
      ['undo', 2],
    ],
  );
  answers[1]!({ show: showOf({ version: 3 }) });
  assert.ok('show' in (await second));
});

test('a move not answered in time is cut and unknown, and those pressed behind it never go', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const { queue, sent, answers } = desk();
  const stalled = queue({ kind: 'take' });
  const behind = [queue({ kind: 'take' }), queue({ kind: 'undo' })];
  await flush();
  t.mock.timers.tick(MOVE_TIMEOUT_MS);
  assert.deepEqual(await stalled, { unknown: true });
  assert.ok(sent[0]!.signal.aborted);
  assert.deepEqual(await Promise.all(behind), [
    { dropped: 'stalled' },
    { dropped: 'stalled' },
  ]);
  assert.equal(sent.length, 1);
  // One pressed after it goes as usual.
  const later = queue({ kind: 'take' });
  await flush();
  assert.equal(sent.length, 2);
  answers[1]!({ show: showOf({ version: 2 }) });
  assert.ok('show' in (await later));
});

test('a move is dropped when the one it needs did not go', async () => {
  const { queue, sent } = desk();
  assert.deepEqual(await queue({ kind: 'take' }, Promise.resolve(false)), {
    dropped: 'needs',
  });
  assert.equal(sent.length, 0);
});
