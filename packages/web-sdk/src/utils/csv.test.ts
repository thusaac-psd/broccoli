import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  csvHeaderLine,
  csvLine,
  guardFormula,
  tableCsv,
  unguardFormula,
} from './csv.ts';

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
    '\uFEFF' +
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
  assert.deepEqual(csv.replace('\uFEFF', '').split('\r\n'), [
    'Display name,Penalty',
    `"'=HYPERLINK(""x"")",-3`,
    "'+1,0",
    "'-team,1",
    "'@cmd,2",
    '',
  ]);
});

test('whitespace or a line break before a formula does not hide it', () => {
  assert.equal(
    csvLine(['   =1', ' \t+1', '\tcmd', '\rline', '\nline', 'a=b', 'x-1']),
    `'   =1,' \t+1,'\tcmd,"'\rline","'\nline",a=b,x-1\r\n`,
  );
});

test('a line holds text, numbers, booleans and empty cells', () => {
  assert.equal(
    csvLine(['张,三', 'said "yes"\nnext', null, 0, -1.5, true, false]),
    '"张,三","said ""yes""\nnext",,0,-1.5,true,false\r\n',
  );
});

test('a header line starts the document with a byte-order mark', () => {
  assert.equal(csvHeaderLine(['a', 'b,c']), '\uFEFFa,"b,c"\r\n');
  assert.equal(
    csvHeaderLine(['x']) + csvLine([1]) + csvLine([2]),
    tableCsv({ columns: ['x'], rows: [[1], [2]] }),
  );
});

test('a verbatim column is written exactly, every other column is guarded', () => {
  const csv = tableCsv(
    {
      columns: ['name', 'password'],
      rows: [
        ['=SUM(A1)', '=SUM(A1)'],
        [' @x', ' @x'],
        ['\n-1', '\n-1'],
      ],
    },
    { verbatim: ['password'] },
  );
  assert.deepEqual(csv.replace('\uFEFF', '').split('\r\n'), [
    'name,password',
    "'=SUM(A1),=SUM(A1)",
    "' @x, @x",
    `"'\n-1","\n-1"`,
    '',
  ]);
});

test('a formula guard comes off to the text it was put on, whatever that was', () => {
  for (const text of [
    '@_@',
    '=1+1',
    '-team',
    '  +1',
    "'@_@",
    "''=1",
    "'quoted'",
    "it's",
    'plain',
    '',
  ]) {
    assert.equal(unguardFormula(guardFormula(text)), text, text);
  }
  assert.equal(guardFormula('@_@'), "'@_@");
  assert.equal(guardFormula("'quoted'"), "'quoted'");
  assert.equal(unguardFormula("'quoted'"), "'quoted'");
});
