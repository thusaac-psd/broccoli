import assert from 'node:assert/strict';
import { test } from 'node:test';

import { resolveShot, type SceneShot } from './shot.ts';

const blank: SceneShot = { scene: 'blank' };

test('an unknown scene keeps the last one and no show keeps it too', () => {
  const board: SceneShot = { scene: 'board', page: 1 };
  assert.deepEqual(resolveShot({ scene: 'bracket', params: {} }, board), board);
  assert.deepEqual(resolveShot(undefined, board), board);
});

test('params of the wrong type are left out', () => {
  const shot = resolveShot(
    { scene: 'board', params: { page: '2', around: -1, notice: '  ' } },
    blank,
  );
  assert.equal(shot.scene, 'board');
  assert.equal(shot.page, undefined);
  assert.equal(shot.around, undefined);
  assert.equal(shot.notice, undefined);
});

test('a shot reads its params', () => {
  const shot = resolveShot(
    { scene: 'first-solve', params: { problem: 'C', notice: 'Hint for B' } },
    blank,
  );
  assert.equal(shot.problem, 'C');
  assert.equal(shot.notice, 'Hint for B');
});

test('a team card names its team by user id', () => {
  assert.equal(
    resolveShot({ scene: 'team', params: { team: 42 } }, blank).team,
    42,
  );
  assert.equal(
    resolveShot({ scene: 'team', params: { team: '42' } }, blank).team,
    undefined,
  );
});

test('a replay reads its team and verdict time, and no other scene does', () => {
  const replay = resolveShot(
    { scene: 'replay', params: { team: 7, verdict_at_ms: 1_797_624_000_000 } },
    blank,
  );
  assert.equal(replay.team, 7);
  assert.equal(replay.verdictAt, 1_797_624_000_000);
  const team = resolveShot(
    { scene: 'team', params: { team: 7, verdict_at_ms: 1 } },
    blank,
  );
  assert.equal(team.verdictAt, undefined);
});
