import assert from 'node:assert/strict';
import test from 'node:test';

import { csvCell, type CsvWords, logCsv } from './log-csv.ts';

const words: CsvWords = {
  header: ['Time (UTC)', 'Kind', 'Action', 'What', 'Team', 'By'],
  move: 'Show',
  playback: 'Recordings',
  opened: 'Opened recordings',
  action: (action) => action.toUpperCase(),
  what: (move) => move.shot?.scene ?? '',
};

test('a cell is quoted only where it must be, and never reads as a formula', () => {
  assert.equal(csvCell('Take'), 'Take');
  assert.equal(csvCell('Li, Hua'), '"Li, Hua"');
  assert.equal(csvCell('say "hi"'), '"say ""hi"""');
  assert.equal(csvCell('two\nlines'), '"two\nlines"');
  assert.equal(csvCell('=HYPERLINK("x")'), `"'=HYPERLINK(""x"")"`);
  assert.equal(csvCell('-1'), "'-1");
  assert.equal(csvCell('@team'), "'@team");
  assert.equal(csvCell('炸鸡块不加辣'), '炸鸡块不加辣');
});

test('moves and playbacks share one table, oldest first, read as UTF-8', () => {
  const csv = logCsv(
    {
      moves: [
        {
          action: 'take',
          shot: { scene: 'board', params: {} },
          held: false,
          at: '2026-12-16T09:00:00.000Z',
          by: 'admin',
          note: null,
        },
        {
          action: 'preview',
          shot: { scene: 'team', params: { team: 1001 } },
          held: false,
          at: '2026-12-16T09:05:00.000Z',
          by: 'dana',
          note: null,
        },
      ],
      playbacks: [
        {
          user_id: 1001,
          username: 'team1',
          display_name: '炸鸡块不加辣',
          viewer: 'admin',
          at: '2026-12-16T09:02:00.000Z',
        },
        {
          user_id: 1002,
          username: null,
          display_name: null,
          viewer: 'lee',
          at: '2026-12-16T09:05:00.000Z',
        },
      ],
    },
    words,
  );
  assert.ok(csv.startsWith('﻿'));
  assert.ok(csv.endsWith('\r\n'));
  assert.deepEqual(csv.slice(1).trimEnd().split('\r\n'), [
    'Time (UTC),Kind,Action,What,Team,By',
    '2026-12-16T09:00:00.000Z,Show,TAKE,board,,admin',
    '2026-12-16T09:02:00.000Z,Recordings,Opened recordings,,炸鸡块不加辣,admin',
    '2026-12-16T09:05:00.000Z,Show,PREVIEW,team,,dana',
    '2026-12-16T09:05:00.000Z,Recordings,Opened recordings,,1002,lee',
  ]);
});
