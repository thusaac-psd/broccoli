import assert from 'node:assert/strict';
import { test } from 'node:test';

import { ceremonyBoard, stageLine, tierLook } from './ceremony.ts';
import type { CeremonyFeed, CeremonyRow } from './feed/types.ts';

const row = (
  user_id: number,
  extra: Partial<CeremonyRow> = {},
): CeremonyRow => ({
  user_id,
  username: `t${user_id}`,
  display_name: `Team ${user_id}`,
  cells: [{ status: 'solved' }, { status: 'pending', pending: 1 }],
  ...extra,
});

const feed = (
  focus: CeremonyFeed['focus'],
  rows = [row(1), row(2)],
): CeremonyFeed => ({
  started: true,
  ended: false,
  problems: [
    { id: 10, label: 'A' },
    { id: 11, label: 'B' },
  ],
  rows,
  focus,
});

test('before the first press the stage says nothing', () => {
  assert.equal(stageLine(feed(undefined)), null);
});

test('an armed cell names its problem and nothing of its result', () => {
  const line = stageLine(feed({ user_id: 2, moment: 'armed', problem: 1 }));
  assert.deepEqual(
    line && { kind: line.kind, label: 'label' in line ? line.label : null },
    {
      kind: 'opening',
      label: 'B',
    },
  );
});

test('a revealed cell says what the board now shows', () => {
  const solved = stageLine(
    feed({ user_id: 1, moment: 'revealed', problem: 0 }),
  );
  assert.equal(solved?.kind, 'solved');
  const missed = stageLine(
    feed({ user_id: 2, moment: 'revealed', problem: 1 }, [
      row(2, {
        cells: [{ status: 'solved' }, { status: 'rejected', rejected: 2 }],
      }),
    ]),
  );
  assert.equal(missed?.kind, 'rejected');
});

test('a place and an award are said only once the feed gives them', () => {
  assert.equal(stageLine(feed({ user_id: 1, moment: 'placed' })), null);
  const placed = stageLine(
    feed({ user_id: 1, moment: 'placed' }, [row(1, { rank: 7 })]),
  );
  assert.deepEqual(placed && placed.kind === 'placed' && placed.rank, 7);
  assert.equal(
    stageLine(feed({ user_id: 1, moment: 'awarded' }, [row(1, { rank: 3 })])),
    null,
  );
  const awarded = stageLine(
    feed({ user_id: 1, moment: 'awarded' }, [
      row(1, { rank: 3, award: { id: 'gold', tier: 1, label_key: 'x.gold' } }),
    ]),
  );
  assert.equal(awarded?.kind === 'awarded' && awarded.labelKey, 'x.gold');
});

test('the ceremony board is never held back', () => {
  const board = ceremonyBoard(feed(undefined));
  assert.equal(board.held_back, false);
  assert.equal(board.rows.length, 2);
});

test('award tiers wear the medal colours, the rest the brand', () => {
  assert.deepEqual([1, 2, 3, 4].map(tierLook), [
    'gold',
    'silver',
    'bronze',
    'brand',
  ]);
});
