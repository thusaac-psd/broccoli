import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { OpsAlert } from '../system/types';
import { alertKey, durationParts, newAlerts } from './alerts.ts';

const alert = (kind: OpsAlert['kind'], severity: OpsAlert['severity']) =>
  ({ kind, severity }) as OpsAlert;

test('an alert is new once, and again when it escalates', () => {
  const seen = new Set([alertKey(alert('verdicts_slow', 'warning'))]);
  assert.deepEqual(
    newAlerts(seen, [
      alert('verdicts_slow', 'warning'),
      alert('system_errors', 'warning'),
    ]).map((a) => a.kind),
    ['system_errors'],
  );
  assert.deepEqual(
    newAlerts(seen, [alert('verdicts_slow', 'critical')]).map((a) => a.kind),
    ['verdicts_slow'],
  );
});

test('durations read in seconds, minutes or hours', () => {
  assert.deepEqual(durationParts(42.4), {
    key: 'ops.duration.seconds',
    seconds: 42,
  });
  assert.deepEqual(durationParts(185), {
    key: 'ops.duration.minutes',
    minutes: 3,
    seconds: 5,
  });
  assert.deepEqual(durationParts(7260), {
    key: 'ops.duration.hours',
    hours: 2,
    minutes: 1,
  });
});
