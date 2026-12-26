import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  batchAction,
  type BatchResult,
  clashesMade,
  parseUsernameList,
} from './participant-batch.ts';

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

test('a header in Chinese is skipped as the import reads it', () => {
  assert.deepEqual(parseUsernameList('\uFEFF用户名\t座位\nt001\tA1'), ['t001']);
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

test('a change clashes with who sits there, teams an undo brings back included', () => {
  const placed = (seat: string) => ({ room: 'Hall A', seat, machine: null });
  const team = (id: number, seat: string, is_deleted = false) => ({
    username: `t${id}`,
    display_name: `Team ${id}`,
    is_deleted,
    ...placed(seat),
  });
  const result = (
    ...changes: Pick<
      BatchResult['changes'][number],
      'username' | 'before' | 'after'
    >[]
  ): BatchResult => ({
    applied: false,
    batch_id: null,
    changes: changes.map((c, i) => ({ user_id: i, display_name: 'x', ...c })),
    unchanged: [],
    kept: [],
    not_found: [],
  });
  const clashes = (now: ReturnType<typeof team>[], made: BatchResult) =>
    clashesMade(now, made).conflicts.map((c) => c.teams.map((t) => t.username));
  const now = [team(1, 'A1'), team(2, 'A2'), team(3, 'A3', true)];
  const back = { username: 't9', before: null, after: placed('A1') };
  assert.deepEqual(clashes(now, result(back)), [['t1', 't9']]);
  // A team the change removes leaves its seat free.
  assert.deepEqual(
    clashes(
      now,
      result(
        { username: 't1', before: placed('A1'), after: null },
        { username: 't2', before: placed('A2'), after: placed('A1') },
      ),
    ),
    [],
  );
  // So does one whose account is deleted.
  assert.deepEqual(
    clashes(
      now,
      result({ username: 't2', before: placed('A2'), after: placed('A3') }),
    ),
    [],
  );
});
