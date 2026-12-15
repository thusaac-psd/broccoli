import assert from 'node:assert/strict';
import { test } from 'node:test';

import { SCENE_NAMES } from '../setup/obs.ts';
import { COLLECTION_NAMES, cutTo, defaultMap, usableMap } from './scene-map.ts';

const NAMES = {
  graphics: ['Program', '节目'],
  studio: ['Studio', '演播室'],
} as const;

test('the collection’s scenes are found by name in either language', () => {
  const map = defaultMap(['Cameras', '演播室', '节目'], NAMES);
  assert.equal(map.board, '节目');
  assert.equal(map.hold, '节目');
  assert.equal(map['lower-third'], '演播室');
  assert.equal(map.blank, '演播室');
  // No studio scene in OBS: those scenes leave OBS alone.
  assert.equal(defaultMap(['Program'], NAMES).blank, null);
});

test('a saved choice holds while OBS has the scene, and a renamed one falls back', () => {
  const fallback = defaultMap(['Program', 'Studio'], NAMES);
  const map = usableMap(
    { board: 'Wide', team: 'Gone', stats: null },
    ['Program', 'Studio', 'Wide'],
    fallback,
  );
  assert.equal(map.board, 'Wide');
  assert.equal(map.team, 'Program');
  assert.equal(map.stats, null, 'left alone on purpose');
  assert.equal(map.blank, 'Studio');
});

test('a take cuts only to a mapped scene OBS is not already on', () => {
  const map = defaultMap(['Program', 'Studio'], NAMES);
  assert.equal(cutTo('lower-third', map, 'Program'), 'Studio');
  assert.equal(cutTo('board', map, 'Program'), null);
  assert.equal(cutTo('bracket-from-the-future', map, 'Studio'), null);
  assert.equal(cutTo('board', { ...map, board: null }, 'Studio'), null);
});

test('the dock finds the desk of the collection it downloads and of older ones', () => {
  const now = defaultMap(Object.values(SCENE_NAMES), COLLECTION_NAMES);
  assert.equal(now.board, 'Program');
  assert.equal(now['lower-third'], 'Desk');
  // A collection imported before the desk scenes calls it Studio.
  const older = defaultMap(
    ['Program', 'Studio', 'Check card'],
    COLLECTION_NAMES,
  );
  assert.equal(older.board, 'Program');
  assert.equal(older['lower-third'], 'Studio');
  const olderZh = defaultMap(['节目', '演播室', '检查卡'], COLLECTION_NAMES);
  assert.equal(olderZh.blank, '演播室');
});
