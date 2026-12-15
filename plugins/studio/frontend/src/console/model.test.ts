import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardRow } from '../feed/types.ts';
import {
  bySeverity,
  cleanParams,
  findTeams,
  GRACE_MS,
  sameShot,
  type Source,
  standing,
  tally,
} from './model.ts';

const source = (patch: Partial<Source>): Source => ({
  source: 'program@obs',
  kind: 'overlay',
  health: 'live',
  key_label: 'OBS',
  showing: 'board',
  show_version: 3,
  data_age_ms: 100,
  release: 'studio@0.1.0',
  address: null,
  last_seen_at: '2026-12-13T10:00:00Z',
  ...patch,
});

test('an overlay counts as not on Program only once a take had time to reach it', () => {
  const onAir = { showing: 'first-solve:C', sinceMs: 10_000 };
  const old = source({ showing: 'board' });
  assert.equal(standing(old, onAir, 10_000 + GRACE_MS - 1), 'live');
  assert.equal(standing(old, onAir, 10_000 + GRACE_MS + 1), 'lagging');
  assert.equal(
    standing(source({ showing: 'first-solve:C' }), onAir, 99_000),
    'live',
  );
  // Still loading its faces, or not an overlay: never lagging.
  assert.equal(standing(source({ showing: 'loading' }), onAir, 99_000), 'live');
  assert.equal(standing(source({ kind: 'mc' }), onAir, 99_000), 'live');
  // The host's own word wins.
  assert.equal(standing(source({ health: 'silent' }), onAir, 99_000), 'silent');
});

test('the troubled sources come first, and are counted', () => {
  const ranked = bySeverity(
    [
      source({ source: 'a' }),
      source({ source: 'b', health: 'behind' }),
      source({ source: 'c', health: 'silent' }),
      source({ source: 'd', health: 'degraded' }),
    ],
    null,
    0,
  );
  assert.deepEqual(
    ranked.map((r) => r.source.source),
    ['c', 'd', 'b', 'a'],
  );
  assert.deepEqual(tally(ranked), {
    live: 1,
    lagging: 0,
    behind: 1,
    degraded: 1,
    silent: 1,
  });
});

const row = (
  user_id: number,
  display_name: string,
  rank: number,
  members: string[] = [],
): BoardRow => ({
  user_id,
  username: `team${user_id}`,
  display_name,
  rank,
  members,
  cells: [],
});

test('a team search matches names, usernames and members, starts of names first', () => {
  const rows = [
    row(1, '北京大学 · 炸鸡块', 1),
    row(2, 'Chicken Nuggets', 2, ['Li Hua']),
    row(3, 'Spicy Chicken', 3),
  ];
  assert.deepEqual(
    findTeams(rows, 'chicken').map((r) => r.user_id),
    [2, 3],
  );
  assert.deepEqual(
    findTeams(rows, 'spicy').map((r) => r.user_id),
    [3],
  );
  assert.deepEqual(
    findTeams(rows, 'li hua').map((r) => r.user_id),
    [2],
  );
  assert.deepEqual(
    findTeams(rows, '炸鸡').map((r) => r.user_id),
    [1],
  );
  assert.deepEqual(
    findTeams(rows, 'TEAM3').map((r) => r.user_id),
    [3],
  );
  assert.deepEqual(findTeams(rows, '  '), []);
});

test('a team search matches a school and a short name', () => {
  const rows = [
    { ...row(1, 'Nuggets', 2), organization: '清华大学', short_name: 'THU1' },
    { ...row(2, 'Fries', 1), organization: '清华大学' },
    row(3, 'Thunder', 3),
  ];
  // Teams of one school come by rank.
  assert.deepEqual(
    findTeams(rows, '清华').map((r) => r.user_id),
    [2, 1],
  );
  assert.deepEqual(
    findTeams(rows, 'thu1').map((r) => r.user_id),
    [1],
  );
});

test('shots compare by what they draw, empty fields left out', () => {
  assert.ok(
    sameShot(
      { scene: 'board', params: { page: 1, notice: '' } },
      { scene: 'board', params: { page: 1 } },
    ),
  );
  assert.ok(
    !sameShot(
      { scene: 'board', params: { page: 1 } },
      { scene: 'board', params: { page: 2 } },
    ),
  );
  assert.deepEqual(cleanParams({ a: ' ', b: 0, c: null, d: 'x' }), {
    b: 0,
    d: 'x',
  });
});
