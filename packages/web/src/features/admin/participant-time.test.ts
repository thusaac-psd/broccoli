import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  reopensEndedTime,
  takesMinutes,
  timeChange,
} from './participant-time.ts';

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

test('extra time reopens only a contestant whose time ran out and moves past now', () => {
  const now = Date.parse('2026-01-01T12:00:00Z');
  const ended = {
    extra_seconds: 600,
    window: { ends_at: '2026-01-01T11:55:00Z', paused_since: null },
  };
  // Five minutes past their end: ten more minutes reopens them, five do not.
  assert.equal(
    reopensEndedTime(ended, timeChange('add_extra_time', '10'), now),
    true,
  );
  assert.equal(
    reopensEndedTime(ended, timeChange('add_extra_time', '5'), now),
    false,
  );
  // Setting extra time counts from the extra time they have: 10 → 20 min.
  assert.equal(
    reopensEndedTime(ended, timeChange('set_extra_time', '20'), now),
    true,
  );
  assert.equal(
    reopensEndedTime(ended, timeChange('set_extra_time', '0'), now),
    false,
  );
  // Running or paused, their time has not run out.
  const running = { ...ended, window: { ends_at: '2026-01-01T12:30:00Z' } };
  assert.equal(
    reopensEndedTime(running, timeChange('add_extra_time', '10'), now),
    false,
  );
  const paused = {
    ...ended,
    window: { ...ended.window, paused_since: '2026-01-01T11:50:00Z' },
  };
  assert.equal(
    reopensEndedTime(paused, timeChange('add_extra_time', '10'), now),
    false,
  );
  assert.equal(reopensEndedTime(ended, timeChange('pause', ''), now), false);
});
