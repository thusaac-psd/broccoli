import assert from 'node:assert/strict';
import { test } from 'node:test';

import { tableCsv } from './csv.ts';

test('a table is RFC 4180 CSV with a byte-order mark and CRLF lines', () => {
  const csv = tableCsv({
    columns: ['Rank', 'Username', 'Display name', 'Score'],
    rows: [
      [1, 'alice', 'Smith, Alice', 100],
      [2, 'bob', 'Team "B"\nLab 2', 92.5],
      [null, 'carol', '第一队', 0],
    ],
  });
  assert.equal(
    csv,
    '﻿' +
      'Rank,Username,Display name,Score\r\n' +
      '1,alice,"Smith, Alice",100\r\n' +
      '2,bob,"Team ""B""\nLab 2",92.5\r\n' +
      ',carol,第一队,0\r\n',
  );
});

test('a text cell a spreadsheet would run as a formula is kept as text', () => {
  const csv = tableCsv({
    columns: ['Display name', 'Penalty'],
    rows: [
      ['=HYPERLINK("x")', -3],
      ['+1', 0],
      ['-team', 1],
      ['@cmd', 2],
    ],
  });
  assert.deepEqual(csv.replace('﻿', '').split('\r\n'), [
    'Display name,Penalty',
    `"'=HYPERLINK(""x"")",-3`,
    "'+1,0",
    "'-team,1",
    "'@cmd,2",
    '',
  ]);
});
