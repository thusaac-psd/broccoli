import assert from 'node:assert/strict';
import { test } from 'node:test';

import { takesMinutes, timeChange } from './participant-time.ts';

test('a pause and a resume take no amount', () => {
  assert.equal(takesMinutes('pause'), false);
  assert.equal(takesMinutes('resume'), false);
  assert.deepEqual(timeChange('pause', ''), { action: 'pause' });
  assert.deepEqual(timeChange('resume', 'ignored'), { action: 'resume' });
});

test('an amount is whole minutes, sent as seconds', () => {
  assert.deepEqual(timeChange('add_extra_time', '15'), {
    action: 'add_extra_time',
    seconds: 900,
  });
  assert.deepEqual(timeChange('set_late_start', '0'), {
    action: 'set_late_start',
    seconds: 0,
  });
  assert.equal(timeChange('set_extra_time', ''), null);
  assert.equal(timeChange('set_extra_time', '2.5'), null);
});

test('time added may be taken back but not be zero; a set amount is 0 to a day', () => {
  assert.deepEqual(timeChange('add_extra_time', '-5'), {
    action: 'add_extra_time',
    seconds: -300,
  });
  assert.equal(timeChange('add_extra_time', '0'), null);
  assert.equal(timeChange('add_extra_time', '1441'), null);
  assert.equal(timeChange('set_extra_time', '-1'), null);
  assert.equal(timeChange('set_late_start', '1441'), null);
  assert.deepEqual(timeChange('set_extra_time', '1440'), {
    action: 'set_extra_time',
    seconds: 86_400,
  });
});
