import assert from 'node:assert/strict';
import { test } from 'node:test';

import { find, nameOf, proseOf, queryOf, score, slips } from './match.ts';
import { readingsOf } from './pinyin.ts';

const record = (id: string, ...names: string[]) => ({
  id,
  names: names.map((n) => nameOf(n, readingsOf)),
});
type Record = ReturnType<typeof record>;

const ids = (records: Record[], text: string) =>
  find([records], text)[0].map((r) => r.record.id);

test('a seat is found however it is typed, the whole one first', () => {
  const seats = [
    record('a70', 'team3', 'Lab 1 A70', 'A70'),
    record('a7', 'team2', 'Lab 1 A7', 'A7'),
    record('b7', 'team1', 'Lab 1 B7', 'B7'),
    record('other', 'team4', 'Lab 2 A7', 'A7'),
  ];
  assert.deepEqual(ids(seats, 'a7'), ['a7', 'other', 'a70']);
  for (const text of ['lab 1 a7', 'Lab1A7', 'LAB1 A-07', 'ｌａｂ１ａ７']) {
    assert.equal(ids(seats, text)[0], 'a7', text);
  }
  assert.deepEqual(ids(seats, 'lab2 a7'), ['other']);
});

test('Chinese names are found by pinyin, initials and their mixes', () => {
  const people = [
    record('qh', '清华大学'),
    record('cq', '重庆大学'),
    record('wxm', '王小明'),
    record('lv', '吕布'),
    record('acm', 'ACM 协会'),
  ];
  for (const [text, id] of [
    ['清华', 'qh'],
    ['qinghua', 'qh'],
    ['qhdx', 'qh'],
    ['qhuadx', 'qh'],
    ['qing hua', 'qh'],
    ['chongqing', 'cq'],
    ['cqdx', 'cq'],
    ['wangxiaoming', 'wxm'],
    ['xiaom', 'wxm'],
    ['lvbu', 'lv'],
    ['lubu', 'lv'],
    ['acmxh', 'acm'],
    // As it sounds without the retroflex, and with a slip.
    ['congqin', 'cq'],
    ['wangxioaming', 'wxm'],
  ]) {
    assert.equal(ids(people, text)[0], id, text);
  }
  assert.deepEqual(ids(people, 'beida'), []);
});

test('typos are forgiven only when nothing matches as typed', () => {
  const problems = [
    record('matrix', 'C', 'Matrix'),
    record('metric', 'D', 'Metric Space'),
    record('path', 'B', 'Shortest Path'),
  ];
  assert.deepEqual(ids(problems, 'matrix'), ['matrix']);
  for (const text of ['matirx', 'matrx', 'mattrix', 'nmatrix']) {
    assert.equal(ids(problems, text)[0], 'matrix', text);
  }
  assert.deepEqual(ids(problems, 'shortst pth'), ['path']);
  assert.deepEqual(ids(problems, 'sp'), ['metric', 'path']);
  assert.deepEqual(ids(problems, 'c'), ['matrix']);
  assert.deepEqual(ids(problems, 'zzzz'), []);
});

test('a number is never read as another number', () => {
  const teams = [record('21', 'team21'), record('22', 'team22')];
  assert.deepEqual(ids(teams, '21'), ['21']);
  assert.deepEqual(ids([record('a1', 'A101')], 'a102'), []);
  assert.deepEqual(ids(teams, 'team23'), []);
});

test('every term is needed, each in any name', () => {
  const problem = record('b', 'B', 'Grid', 'Spring Qualifier');
  assert.deepEqual(ids([problem], 'qualifier b'), ['b']);
  assert.deepEqual(ids([problem], 'qualifier c'), []);
});

test('running text is found by what it says alone', () => {
  const question = {
    id: 'q',
    names: [proseOf('Is the graph always connected? 图是连通的吗')],
  };
  assert.deepEqual(ids([question], 'graph'), ['q']);
  assert.deepEqual(ids([question], '连通'), ['q']);
  assert.deepEqual(ids([question], 'itg'), []);
  assert.deepEqual(ids([question], 'grahp'), []);
});

test('nothing typed finds nothing, and symbols alone neither', () => {
  assert.equal(score([nameOf('A', readingsOf)], queryOf('  '), true), 0);
  assert.equal(score([nameOf('A', readingsOf)], queryOf('--'), true), 0);
});

test('slips count single letters and swaps', () => {
  assert.equal(slips('matirx', 'matrix', 2), 1);
  assert.equal(slips('mat', 'matrix', 2), 0);
  assert.equal(slips('abcdef', 'uvwxyz', 2), 3);
});

test('a site of 20,000 accounts is searched between two key presses', () => {
  const people = Array.from({ length: 20_000 }, (_, i) =>
    record(String(i), `team${i}`, `王小明${i}`, `Lab ${i % 9} A${i}`),
  );
  const start = performance.now();
  ids(people, 'wangxioaming');
  assert.ok(performance.now() - start < 1500);
});
