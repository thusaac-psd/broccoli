import assert from 'node:assert/strict';
import test from 'node:test';

import { tableCsv } from '@broccoli/web-sdk/utils';

import {
  bulkUsersProblem,
  IMPORT_BATCH_SIZE,
  importBatches,
  normalizeBulkUsers,
  parseTeamRoster,
  parseUserList,
  readUserList,
  rosterRenames,
  seatsToAssign,
} from './bulk-users.ts';

test('normalizes usernames while preserving supplied passwords exactly', () => {
  assert.deepEqual(
    normalizeBulkUsers([
      ' alice ',
      { username: 'bob', password: ' supplied_pass ' },
      { username: 'carol', password: null },
    ]),
    [
      { username: 'alice', display_name: 'alice', password: undefined },
      { username: 'bob', display_name: 'bob', password: ' supplied_pass ' },
      { username: 'carol', display_name: 'carol', password: undefined },
    ],
  );
});

test('preserves independent Unicode names and defaults blank names for legacy imports', () => {
  const users = normalizeBulkUsers([
    { username: 'a', display_name: ' 第一队 🌱 ' },
    { username: 'b', display_name: '第一队 🌱' },
    { username: 'c', display_name: '  ' },
    { username: 'd', display_name: null },
    { username: 'e', display_name: '🌱'.repeat(64) },
  ]);
  assert.deepEqual(
    users.map((u) => u.display_name),
    ['第一队 🌱', '第一队 🌱', 'c', 'd', '🌱'.repeat(64)],
  );
});

test('rejects malformed display names before sending an import', () => {
  for (const display_name of [
    123,
    false,
    {},
    '张'.repeat(65),
    'bad\nname',
    'bad\0name',
    '\uFFFDUUU',
  ]) {
    assert.throws(
      () => normalizeBulkUsers([{ username: 'a', display_name }]),
      /InvalidDisplayName/,
    );
  }
});

test('rejects invalid and duplicate usernames before an import', () => {
  for (const input of [
    [],
    {},
    ['valid', 'bad-name'],
    ['duplicate', ' Duplicate '],
    [{ username: 'x'.repeat(33) }],
    [''],
  ]) {
    assert.throws(() => normalizeBulkUsers(input));
  }
});

test('explicit invalid passwords never become generated passwords', () => {
  for (const password of ['', 'short', 123, false, 'é'.repeat(65)]) {
    assert.throws(
      () => normalizeBulkUsers([{ username: 'alice', password }]),
      /admin.bulkParticipantsInvalidPassword/,
    );
  }
  assert.equal(
    normalizeBulkUsers([{ username: 'alice', password: 'é'.repeat(64) }])[0]
      .password,
    'é'.repeat(64),
  );
});

test('a CSV roster with a header reads its columns by name, quoted fields included', () => {
  const csv =
    '﻿Username,Password,Display_Name\r\n' +
    'alice,secret_pass1,"Smith, Alice"\r\n' +
    '\r\n' +
    'bob,,"Team ""B"""\r\n' +
    'carol,,\r\n';
  assert.deepEqual(parseUserList(csv), [
    {
      username: 'alice',
      display_name: 'Smith, Alice',
      password: 'secret_pass1',
    },
    { username: 'bob', display_name: 'Team "B"', password: undefined },
    { username: 'carol', display_name: 'carol', password: undefined },
  ]);
});

test('a CSV roster without a header is username, display name, password', () => {
  assert.deepEqual(
    parseUserList('team001,Team One,custom_pass123\nteam002\n'),
    [
      {
        username: 'team001',
        display_name: 'Team One',
        password: 'custom_pass123',
      },
      { username: 'team002', display_name: 'team002', password: undefined },
    ],
  );
});

test('a JSON roster is read as before', () => {
  assert.deepEqual(parseUserList(' ["alice", {"username": "bob"}]'), [
    { username: 'alice', display_name: 'alice', password: undefined },
    { username: 'bob', display_name: 'bob', password: undefined },
  ]);
});

test('a CSV roster that cannot be read says why', () => {
  for (const [csv, key] of [
    ['alice,Alice,secret_pass1,extra\n', 'users.create.csvNeedsHeader'],
    [
      'username,password\nalice,secret_pass1,extra\n',
      'users.create.csvTooManyFields',
    ],
    ['alice,"Alice\n', 'users.create.csvUnclosedQuote'],
    ['username\n', 'admin.bulkParticipantsEmpty'],
  ] as const) {
    assert.throws(
      () => parseUserList(csv),
      (error) => bulkUsersProblem(error) === key,
      csv,
    );
  }
});

test('a roster of a 5,000-seat round is one import, sent in batches the server takes', () => {
  const csv = Array.from({ length: 5000 }, (_, i) => `seat_${i}`).join('\n');
  const users = parseUserList(csv);
  assert.equal(users.length, 5000);
  const batches = importBatches(users);
  assert.ok(batches.length > 1);
  assert.ok(batches.every((batch) => batch.length <= IMPORT_BATCH_SIZE));
  assert.deepEqual(batches.flat(), users);
  assert.throws(
    () =>
      parseUserList(
        csv +
          '\n' +
          csv.replaceAll('seat_', 'more_') +
          '\n' +
          csv.replaceAll('seat_', 'extra_'),
      ),
    (error) => bulkUsersProblem(error) === 'users.create.tooMany',
  );
});

test('enrolment reads the username and display name columns of the user-import CSV, by spreadsheet row', () => {
  const csv =
    '\uFEFFusername,display_name,password\r\n' +
    'alice,"Smith, Alice",secret_pass1\r\n' +
    'bob, Bob ,\r\n' +
    'carol,,\r\n';
  assert.deepEqual(parseTeamRoster(csv), {
    entries: [
      {
        row: 2,
        username: 'alice',
        display_name: 'Smith, Alice',
        password: 'secret_pass1',
      },
      { row: 3, username: 'bob', display_name: 'Bob' },
      { row: 4, username: 'carol' },
    ],
    skipped: [],
    hasSeats: false,
    headerless: false,
    ignoredColumns: [],
  });
  assert.deepEqual(parseTeamRoster('alice,Alice\nbob\n').entries, [
    { row: 1, username: 'alice', display_name: 'Alice' },
    { row: 2, username: 'bob' },
  ]);
  assert.deepEqual(parseTeamRoster('username\nalice\n').entries, [
    { row: 2, username: 'alice' },
  ]);
});

test('enrolment skips a row whose display name no account can have', () => {
  const roster = parseTeamRoster(
    `username,display_name\nalice,${'x'.repeat(65)}\nbob,${'名'.repeat(64)}\n`,
  );
  assert.deepEqual(roster.entries, [
    { row: 3, username: 'bob', display_name: '名'.repeat(64) },
  ]);
  assert.deepEqual(roster.skipped, [
    { row: 2, username: 'alice', reason: 'invalidName' },
  ]);
});

test('a roster renames only the accounts whose display name it changes', () => {
  const roster = parseTeamRoster(
    'username,display_name\nTEAM001,清华一队\nteam002,team002\nteam003,\nteam004,Four\n',
  );
  assert.deepEqual(
    rosterRenames(roster.entries, [
      { id: 1, username: 'team001', display_name: 'team001' },
      { id: 2, username: 'team002', display_name: 'team002' },
      { id: 3, username: 'team003', display_name: 'team003' },
    ]),
    [
      {
        row: 2,
        user_id: 1,
        username: 'team001',
        from: 'team001',
        to: '清华一队',
      },
    ],
  );
});

test('enrolment skips a bad or repeated row and names it, keeping the rest', () => {
  const roster = parseTeamRoster(
    'username,display_name\nalice\nnot valid!\n,No name\nALICE\nbob\n',
  );
  assert.deepEqual(roster.entries, [
    { row: 2, username: 'alice' },
    { row: 6, username: 'bob' },
  ]);
  assert.deepEqual(roster.skipped, [
    { row: 3, username: 'not valid!', reason: 'invalid' },
    { row: 4, username: '', reason: 'invalid' },
    { row: 5, username: 'ALICE', reason: 'duplicate' },
  ]);
});

test('a 5,000-row roster reads whole, each team by its spreadsheet row', () => {
  const csv =
    'username,display_name,password\n' +
    Array.from(
      { length: 5000 },
      (_, i) => `seat_${i + 1},Seat ${i + 1},pass_${i + 1}_xyz`,
    ).join('\n');
  const roster = parseTeamRoster(csv);
  assert.equal(roster.entries.length, 5000);
  assert.deepEqual(roster.skipped, []);
  assert.deepEqual(roster.entries[499], {
    row: 501,
    username: 'seat_500',
    display_name: 'Seat 500',
    password: 'pass_500_xyz',
  });
});

test('an enrolment roster that cannot be read says why', () => {
  for (const [csv, key] of [
    ['alice,"Alice\n', 'users.create.csvUnclosedQuote'],
    ['username\n', 'admin.bulkParticipantsEmpty'],
    [
      Array.from({ length: 10_001 }, (_, i) => `u${i}`).join('\n'),
      'users.create.tooMany',
    ],
  ] as const) {
    assert.throws(
      () => parseTeamRoster(csv),
      (error) => bulkUsersProblem(error) === key,
      csv.slice(0, 40),
    );
  }
});

test('an enrolment roster may say where each contestant sits', () => {
  const roster = parseTeamRoster(
    'username,display_name,room,seat\nalice,Alice,Hall B, B12 \nbob,Bob,,\n',
  );
  assert.equal(roster.hasSeats, true);
  assert.deepEqual(roster.entries, [
    {
      row: 2,
      username: 'alice',
      display_name: 'Alice',
      room: 'Hall B',
      seat: 'B12',
    },
    { row: 3, username: 'bob', display_name: 'Bob', room: null, seat: null },
  ]);
});

test('a sheet of only seats reads by its header', () => {
  assert.deepEqual(parseTeamRoster('username,seat\nalice,7\n').entries, [
    { row: 2, username: 'alice', seat: '7' },
  ]);
});

test('the seats sent carry only the columns the sheet has, a blank cell as null', () => {
  const send = (sheet: string) => seatsToAssign(parseTeamRoster(sheet).entries);
  assert.deepEqual(send('username,seat\nAlice,7\nbob,\n'), [
    { username: 'Alice', seat: '7' },
    { username: 'bob', seat: null },
  ]);
  assert.deepEqual(
    send(
      'username,display_name,password,room,hostname,members,short_name\n' +
        'alice,Alice,long_pass1,,lab-1,,A\n',
    ),
    [
      {
        username: 'alice',
        room: null,
        machine: 'lab-1',
        members: [],
        short_name: 'A',
      },
    ],
  );
});

test('a roster may list each team’s members, split on ; 、 ， or |', () => {
  const roster = parseTeamRoster(
    'username,display_name,members\n' +
      'alice,Team A,"张三、李四，王五; Wang, Wu | "\n' +
      'bob,Team B,\n',
  );
  assert.equal(roster.hasSeats, true);
  assert.deepEqual(roster.entries, [
    {
      row: 2,
      username: 'alice',
      display_name: 'Team A',
      members: ['张三', '李四', '王五', 'Wang, Wu'],
    },
    { row: 3, username: 'bob', display_name: 'Team B', members: [] },
  ]);
});

test('a roster row with more members than a team may list is skipped', () => {
  const eleven = Array.from({ length: 11 }, (_, i) => `m${i}`).join(';');
  const roster = parseTeamRoster(
    `username,members\nalice,${eleven}\nbob,Bob\n`,
  );
  assert.deepEqual(
    roster.skipped.map((s) => [s.username, s.reason]),
    [['alice', 'invalidMembers']],
  );
  assert.deepEqual(roster.entries[0]!.members, ['Bob']);
});

test('a roster may give each team its school, short name and pronunciation', () => {
  const roster = parseTeamRoster(
    'username,organization,short_name\n' +
      'alice, 清华大学 ,THU-1\n' +
      'bob,,\n' +
      `cara,MIT,${'x'.repeat(33)}\n`,
  );
  assert.equal(roster.hasSeats, true);
  assert.deepEqual(roster.entries, [
    {
      row: 2,
      username: 'alice',
      organization: '清华大学',
      short_name: 'THU-1',
    },
    { row: 3, username: 'bob', organization: null, short_name: null },
  ]);
  assert.deepEqual(
    roster.skipped.map((s) => [s.username, s.reason]),
    [['cara', 'invalidProfile']],
  );
});

test("the user import leaves out the columns that are not an account's and names them", () => {
  assert.deepEqual(
    readUserList(
      'Username,Display Name,Room,seat,Hostname,Coach\nalice,Alice,Hall A,A1,lab-01,Dr. Li\n',
    ),
    {
      users: [
        { username: 'alice', display_name: 'Alice', password: undefined },
      ],
      ignoredColumns: ['Room', 'seat', 'Hostname', 'Coach'],
    },
  );
  assert.deepEqual(readUserList('alice\n').ignoredColumns, []);
});

test('a team roster reads accounts, seats, machines and members from one sheet', () => {
  const roster = parseTeamRoster(
    [
      'username,display_name,password,room,seat,hostname,members,coach',
      'team1,Team One, pass word 1 ,Hall A,A1,lab-a-01,Ann; Bo,THU',
      'team2,Team Two,,Hall A,,,,',
      'team3,,short,Hall A,A3,,,',
      'team4,,,Hall A,A4,bad host,,',
      `team5,,,${'x'.repeat(65)},A5,,,`,
    ].join('\n'),
  );
  assert.deepEqual(roster.entries, [
    {
      row: 2,
      username: 'team1',
      display_name: 'Team One',
      password: ' pass word 1 ',
      room: 'Hall A',
      seat: 'A1',
      machine: 'lab-a-01',
      members: ['Ann', 'Bo'],
    },
    {
      row: 3,
      username: 'team2',
      display_name: 'Team Two',
      room: 'Hall A',
      seat: null,
      machine: null,
      members: [],
    },
  ]);
  assert.deepEqual(
    roster.skipped.map((s) => [s.row, s.reason]),
    [
      [4, 'invalidPassword'],
      [5, 'invalidMachine'],
      [6, 'invalidSeat'],
    ],
  );
  assert.deepEqual(roster.ignoredColumns, ['coach']);
  assert.equal(roster.hasSeats, true);
});

test('a team roster may be JSON, of usernames or of rows', () => {
  const roster = parseTeamRoster(
    JSON.stringify([
      'alice',
      { username: 'team1', room: 'Hall A', members: ['Ann', 'Bo'], age: 3 },
    ]),
  );
  assert.deepEqual(roster.entries, [
    { row: 1, username: 'alice', room: null, members: [] },
    {
      row: 2,
      username: 'team1',
      room: 'Hall A',
      members: ['Ann', 'Bo'],
    },
  ]);
  assert.deepEqual(roster.ignoredColumns, ['age']);
  assert.throws(
    () => parseTeamRoster('[{'),
    (error) => bulkUsersProblem(error) === 'admin.bulkParticipantsInvalidJson',
  );
});

test('a roster is split on the separator it uses: comma, tab or semicolon', () => {
  const rows = [
    { row: 2, username: 'team1', display_name: 'A, B', room: 'Hall; A' },
    { row: 3, username: 'team2', room: null },
  ];
  for (const sheet of [
    'username,display_name,room\nteam1,"A, B",Hall; A\nteam2,,\n',
    'username\tdisplay_name\troom\r\nteam1\tA, B\tHall; A\r\nteam2\t\t\r\n',
    'username;display_name;room\nteam1;A, B;"Hall; A"\nteam2;;\n',
  ]) {
    assert.deepEqual(parseTeamRoster(sheet).entries, rows, sheet);
  }
  // Without a header the first row decides, a quoted field aside.
  assert.deepEqual(parseTeamRoster('team1;"A, B";long_pass1\n').entries, [
    {
      row: 1,
      username: 'team1',
      display_name: 'A, B',
      password: 'long_pass1',
    },
  ]);
  assert.deepEqual(parseUserList('team1\tTeam, One\tlong;pass1\n'), [
    {
      username: 'team1',
      display_name: 'Team, One',
      password: 'long;pass1',
    },
  ]);
});

test('a header may name the columns in Chinese or as a venue does', () => {
  for (const [header, column] of [
    ['用户名', 'username'],
    ['账号', 'username'],
    ['帐号', 'username'],
    ['队名', 'display_name'],
    ['队伍', 'display_name'],
    ['队伍名称', 'display_name'],
    ['名称', 'display_name'],
    ['姓名', 'display_name'],
    ['Team', 'display_name'],
    ['Team Name', 'display_name'],
    ['name', 'display_name'],
    ['密码', 'password'],
    ['教室', 'room'],
    ['赛场', 'room'],
    ['机房', 'room'],
    ['考场', 'room'],
    ['房间', 'room'],
    ['座位', 'seat'],
    ['座位号', 'seat'],
    ['主机名', 'machine'],
    ['机器', 'machine'],
    ['机器名', 'machine'],
    ['Hostname', 'machine'],
    ['队员', 'members'],
    ['成员', 'members'],
    ['学校', 'organization'],
    ['单位', 'organization'],
    ['School', 'organization'],
    ['简称', 'short_name'],
  ] as const) {
    const [head, row] =
      column === 'username'
        ? [`${header},seat`, 'team1,value_01']
        : [`username,${header}`, 'team1,value_01'];
    const roster = parseTeamRoster(`${head}\n${row}\n`);
    assert.deepEqual(roster.ignoredColumns, [], header);
    const entry = roster.entries[0]!;
    assert.equal(entry.username, 'team1', header);
    if (column !== 'username') {
      assert.deepEqual(
        entry[column],
        column === 'members' ? ['value_01'] : 'value_01',
        header,
      );
    }
  }
});

test('two headers for one column read the plainer one, and name the other', () => {
  // The column's own name wins over another word for it.
  let roster = parseTeamRoster(
    'username,姓名,display_name\nteam1,张三,清华一队\n',
  );
  assert.equal(roster.entries[0]!.display_name, '清华一队');
  assert.deepEqual(roster.ignoredColumns, ['姓名']);
  // `team` beside a real name is the team's number as likely as its name.
  roster = parseTeamRoster('username,team,队名\nteam1,17,清华一队\n');
  assert.equal(roster.entries[0]!.display_name, '清华一队');
  assert.deepEqual(roster.ignoredColumns, ['team']);
  // A person, a number or any other name is not the team's beside its own.
  roster = parseTeamRoster('账号,姓名,队名,教室\nteam1,张三,清华一队,一教\n');
  assert.equal(roster.entries[0]!.display_name, '清华一队');
  assert.deepEqual(roster.ignoredColumns, ['姓名']);
  roster = parseTeamRoster('账号,队伍,名称,队伍名称\nteam1,17,THU,清华一队\n');
  assert.equal(roster.entries[0]!.display_name, '清华一队');
  assert.deepEqual(roster.ignoredColumns, ['队伍', '名称']);
  // Which of `team` and `name` names the team cannot be told: neither does.
  roster = parseTeamRoster('username,team,name\nteam1,17,Li Lei\n');
  assert.equal(roster.entries[0]!.display_name, undefined);
  assert.deepEqual(roster.ignoredColumns, ['team', 'name']);
});

test('a sheet whose columns cannot be told is refused, never read by position', () => {
  for (const sheet of [
    // A header with no username column.
    '编号,名称,教室\n1,清华一队,Laboratory 1\n',
    'team,room,seat\nteam1,Laboratory 1,A1\n',
    '队名\n清华一队\n',
    // No header, and more cells than username, display_name, password.
    'team1,Team One,Laboratory 1,A1\nteam2,Team Two,Laboratory 1,A2\n',
    'team0\nteam1,Team One,Laboratory 1,A1\n',
    // A first row that names no account.
    'Contest teams 2026\nteam1,Team One\n',
  ]) {
    for (const parse of [parseTeamRoster, parseUserList]) {
      assert.throws(
        () => parse(sheet),
        (error) => bulkUsersProblem(error) === 'users.create.csvNeedsHeader',
        sheet,
      );
    }
  }
  // Empty cells a spreadsheet pads a row with name nothing.
  const roster = parseTeamRoster('team1,Team One,,,\nteam2,,long_pass1,,\n');
  assert.deepEqual(roster.entries, [
    { row: 1, username: 'team1', display_name: 'Team One' },
    { row: 2, username: 'team2', password: 'long_pass1' },
  ]);
  assert.equal(roster.headerless, true);
  assert.equal(
    parseTeamRoster('team1,Team One,password\n').entries[0]!.password,
    'password',
  );
});

test('a sheet the app saved reads back as it was, formula guards aside', () => {
  const rows = [
    ['team1', '@_@', '=pass word', '-1', '+A1', '=Ann; Bo'],
    ['team2', "'@_@", "'=quoted", "'Hall'", '', '- Li'],
  ];
  const roster = parseTeamRoster(
    tableCsv(
      {
        columns: [
          'username',
          'display_name',
          'password',
          'room',
          'seat',
          'members',
        ],
        rows,
      },
      { verbatim: ['password'] },
    ),
  );
  assert.deepEqual(
    roster.entries.map((e) => [
      e.username,
      e.display_name,
      e.password,
      e.room,
      e.seat ?? '',
      e.members?.join('; '),
    ]),
    rows,
  );
});

test('a quote opens a quoted field only at its start', () => {
  const names = (text: string) =>
    parseTeamRoster(text).entries.map((entry) => entry.display_name);
  assert.deepEqual(
    names('username,display_name\nt1,The "Best" Team\nt2,5" Disk\nt3,Last\n'),
    ['The "Best" Team', '5" Disk', 'Last'],
  );
  assert.deepEqual(names('username,display_name\nt1,"The ""Best"", Team"\n'), [
    'The "Best", Team',
  ]);
  // The separator is told by the same rule: a stray quote hides no tab.
  assert.deepEqual(names('username\tteam "A"\tdisplay_name\nt1\t1\tOne\n'), [
    'One',
  ]);
  assert.deepEqual(
    names('username,5" disk,display_name\nt1,\t,One\nt2,\t,Two\n'),
    ['One', 'Two'],
  );
  assert.deepEqual(
    names('\uFEFF"user\tname";username;display_name\nx;t1;One\n'),
    ['One'],
  );
});

test('a row with more cells than the header has columns is skipped and named', () => {
  const roster = parseTeamRoster(
    'username,display_name,room\nt1,Tsinghua, Team 1,Hall A\nt2,Two,Hall A,,\n',
  );
  assert.deepEqual(roster.skipped, [
    { row: 2, username: 't1', reason: 'extraCells' },
  ]);
  assert.deepEqual(roster.entries, [
    { row: 3, username: 't2', display_name: 'Two', room: 'Hall A' },
  ]);
});

test('blank lines count in the row numbers a sheet is read by', () => {
  const roster = parseTeamRoster(
    '\nusername,display_name\r\nt1,"One\nTeam"\n\n\nt2,Two\n',
  );
  assert.deepEqual(
    [...roster.entries, ...roster.skipped]
      .map(({ row, username }) => [row, username])
      .sort(),
    [
      [3, 't1'],
      [6, 't2'],
    ],
  );
  assert.equal(parseTeamRoster('\nt1\n\nt2\n').entries[1]!.row, 4);
});
