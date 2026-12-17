import assert from 'node:assert/strict';
import test from 'node:test';

import { parseTeamRoster } from '../user-management/lib/bulk-users.ts';
import {
  planTeamImport,
  teamCredentials,
  teamImportRequests,
} from './team-import.ts';

const roster = parseTeamRoster(
  [
    'username,display_name,password,room,seat',
    'new1,New One,secret_pass1,Hall A,A1',
    'new2,,,Hall A,A2',
    'old1,Renamed,secret_pass2,Hall A,A3',
    'IN1,,,Hall B,B1',
  ].join('\n'),
);
const accounts = [
  { id: 1, username: 'old1', display_name: 'Old One' },
  { id: 2, username: 'in1', display_name: 'In One' },
];
const participants = [
  { username: 'in1', display_name: 'In One', room: 'Hall A', seat: 'A9' },
  { username: 'in2', display_name: 'In Two', room: 'Hall A', seat: 'A1' },
  { username: 'gone', display_name: 'Gone', is_deleted: true },
];

test('one roster creates the missing accounts, enrols the rest and seats everyone', () => {
  const plan = planTeamImport(roster, accounts, participants);
  assert.deepEqual(plan.counts, { create: 2, enroll: 1, enrolled: 1 });
  assert.deepEqual(
    plan.rows.map((r) => [r.entry.username, r.action, r.display_name]),
    [
      ['new1', 'create', 'New One'],
      ['new2', 'create', 'new2'],
      ['old1', 'enroll', 'Renamed'],
      ['IN1', 'enrolled', 'In One'],
    ],
  );
  assert.deepEqual(
    plan.renames.map((r) => [r.username, r.from, r.to]),
    [['old1', 'Old One', 'Renamed']],
  );
  // An account that exists keeps its password; a new one without gets one.
  assert.deepEqual(
    plan.passwordsIgnored.map((e) => e.username),
    ['old1'],
  );
  assert.equal(plan.passwordsGenerated, 1);
  assert.equal(plan.moved, 1);
  assert.deepEqual(plan.rows[3]!.before, { room: 'Hall A', seat: 'A9' });
  // The seating to check holds everyone, the roster's teams where it puts
  // them: the new team lands on a seat a team outside the roster has.
  assert.deepEqual(
    plan.seating.map((t) => [t.username, t.room, t.seat]).sort(),
    [
      ['in1', 'Hall B', 'B1'],
      ['in2', 'Hall A', 'A1'],
      ['new1', 'Hall A', 'A1'],
      ['new2', 'Hall A', 'A2'],
      ['old1', 'Hall A', 'A3'],
    ],
  );
});

test('the requests create in batches the server takes and enrol existing accounts once', () => {
  const plan = planTeamImport(roster, accounts, participants);
  assert.deepEqual(teamImportRequests(plan), [
    {
      usernames: ['old1'],
      create_users: [
        { username: 'new1', display_name: 'New One', password: 'secret_pass1' },
        { username: 'new2' },
      ],
    },
  ]);
  const big = parseTeamRoster(
    Array.from({ length: 1200 }, (_, i) => `u${i}`).join('\n'),
  );
  const requests = teamImportRequests(
    planTeamImport(big, [{ id: 1, username: 'u0', display_name: 'u0' }], []),
  );
  assert.deepEqual(
    requests.map((r) => [r.usernames.length, r.create_users.length]),
    [
      [1, 500],
      [0, 500],
      [0, 199],
    ],
  );
  const none = planTeamImport(parseTeamRoster('in1\n'), accounts, participants);
  assert.deepEqual(teamImportRequests(none), []);
});

test('the credentials file lists each created account with its seat', () => {
  const plan = planTeamImport(roster, accounts, participants);
  assert.deepEqual(
    teamCredentials(plan, [
      { username: 'new2', display_name: 'new2', password: 'generated1' },
    ]),
    [
      {
        username: 'new2',
        display_name: 'new2',
        password: 'generated1',
        room: 'Hall A',
        seat: 'A2',
      },
    ],
  );
});
