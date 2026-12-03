import assert from 'node:assert/strict';
import test from 'node:test';

import { parseUserList } from './bulk-users.ts';
import { credentialsCsv } from './user-credentials.ts';

const created = [
  { username: 'alice', display_name: 'Smith, Alice', password: 'a1b2c3d4' },
  { username: 'bob', display_name: 'Team "B", Lab 2', password: 'p@ss,w"rd' },
  { username: 'carol', display_name: '第一队', password: 'Zq8!x#Kp' },
];

test('the credentials of an import are a CSV a spreadsheet opens as UTF-8', () => {
  assert.equal(
    credentialsCsv(created),
    '\uFEFF' +
      'username,display_name,password\r\n' +
      'alice,"Smith, Alice",a1b2c3d4\r\n' +
      'bob,"Team ""B"", Lab 2","p@ss,w""rd"\r\n' +
      'carol,第一队,Zq8!x#Kp\r\n',
  );
});

test('a password is written exactly, a display name never runs as a formula', () => {
  const csv = credentialsCsv([
    { username: 'dave', display_name: '=HYPERLINK("x")', password: '@-=+1234' },
  ]);
  assert.equal(csv.split('\r\n')[1], `dave,"'=HYPERLINK(""x"")",@-=+1234`);
});

test('the credentials file reads back as the roster that made the accounts', () => {
  assert.deepEqual(parseUserList(credentialsCsv(created)), created);
});
