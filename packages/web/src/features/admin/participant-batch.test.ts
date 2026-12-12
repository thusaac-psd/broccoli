import assert from 'node:assert/strict';
import { test } from 'node:test';

import { batchAction, parseUsernameList } from './participant-batch.ts';

test('a pasted list gives one username per name, each once', () => {
  assert.deepEqual(parseUsernameList('alice\n bob \n\nAlice\ncarol dave'), [
    'alice',
    'bob',
    'carol',
    'dave',
  ]);
});

test('a CSV gives its first column, without the header', () => {
  assert.deepEqual(
    parseUsernameList(
      'username,room,seat\r\nt001,Hall A,A1\r\nt002;B\nt003\tC',
    ),
    ['t001', 't002', 't003'],
  );
});

test('a name that only looks like the header is kept past the first line', () => {
  assert.deepEqual(parseUsernameList('a\nusername'), ['a', 'username']);
});

test('an action carries only the fields it uses', () => {
  assert.deepEqual(batchAction('unenroll', 'X', 'Y'), { kind: 'unenroll' });
  assert.deepEqual(batchAction('move_room', 'Hall B', 'B1'), {
    kind: 'move_room',
    room: 'Hall B',
  });
  assert.deepEqual(batchAction('set_seat', '', 'B1'), {
    kind: 'set_seat',
    room: '',
    seat: 'B1',
  });
});
