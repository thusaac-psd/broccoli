import assert from 'node:assert/strict';
import test from 'node:test';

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
    ['alice,Alice,secret_pass1,extra\n', 'users.create.csvTooManyFields'],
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
    'username\nalice\nnot valid!\n,No name\nALICE\nbob\n',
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

test('a column the plan leaves out keeps what each contestant has', () => {
  const plan = parseTeamRoster('username,seat\nAlice,7\nbob,\ncara,9\n');
  assert.deepEqual(
    seatsToAssign(plan.entries, [
      { username: 'alice', room: 'Hall A', seat: 'A1' },
      { username: 'bob', room: 'Hall B', seat: 'B2' },
    ]),
    [
      {
        username: 'Alice',
        room: 'Hall A',
        seat: '7',
        machine: null,
        members: [],
        organization: null,
        short_name: null,
        pronunciation: null,
      },
      {
        username: 'bob',
        room: 'Hall B',
        seat: null,
        machine: null,
        members: [],
        organization: null,
        short_name: null,
        pronunciation: null,
      },
      {
        username: 'cara',
        room: null,
        seat: '9',
        machine: null,
        members: [],
        organization: null,
        short_name: null,
        pronunciation: null,
      },
    ],
  );
});

test('a roster may list each team’s members, split on ; 、 or |', () => {
  const roster = parseTeamRoster(
    'username,display_name,members\n' +
      'alice,Team A,"张三、李四; Wang, Wu | "\n' +
      'bob,Team B,\n',
  );
  assert.equal(roster.hasSeats, true);
  assert.deepEqual(roster.entries, [
    {
      row: 2,
      username: 'alice',
      display_name: 'Team A',
      members: ['张三', '李四', 'Wang, Wu'],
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

test('members the plan leaves out keep what each team has', () => {
  const plan = parseTeamRoster('username,seat\nalice,7\n');
  assert.deepEqual(
    seatsToAssign(plan.entries, [
      { username: 'alice', room: null, seat: 'A1', members: ['Ann', 'Bo'] },
    ]),
    [
      {
        username: 'alice',
        room: null,
        seat: '7',
        machine: null,
        members: ['Ann', 'Bo'],
        organization: null,
        short_name: null,
        pronunciation: null,
      },
    ],
  );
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
  // A column the roster leaves out keeps what the team has.
  assert.deepEqual(
    seatsToAssign(roster.entries.slice(0, 1), [
      { username: 'alice', room: 'A', seat: '1', pronunciation: 'ching-hwa' },
    ]),
    [
      {
        username: 'alice',
        room: 'A',
        seat: '1',
        machine: null,
        members: [],
        organization: '清华大学',
        short_name: 'THU-1',
        pronunciation: 'ching-hwa',
      },
    ],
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
      'username,display_name,password,room,seat,hostname,members,school',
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
  assert.deepEqual(roster.ignoredColumns, ['school']);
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
