import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { OpsAlert } from '../system/types';
import { alertTarget, durationParts, newAlerts, seenAlerts } from './alerts.ts';

const alert = (
  kind: OpsAlert['kind'],
  severity: OpsAlert['severity'],
  newest_at: string | null = null,
) => ({ kind, severity, newest_at }) as OpsAlert;

test('an alert is new once, and again when it escalates', () => {
  const seen = seenAlerts([alert('verdicts_slow', 'warning')]);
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

test('another question or report is news while its alert stands', () => {
  const at = (s: number) => new Date(s * 1000).toISOString();
  const seen = seenAlerts([alert('questions_waiting', 'warning', at(100))]);
  const fresh = (now: OpsAlert) => newAlerts(seen, [now]).length;
  assert.equal(fresh(alert('questions_waiting', 'warning', at(100))), 0);
  assert.equal(fresh(alert('questions_waiting', 'warning', at(200))), 1);
  // The latest question answered leaves an older one waiting: not news.
  assert.equal(fresh(alert('questions_waiting', 'warning', at(50))), 0);
  assert.equal(fresh(alert('questions_waiting', 'critical', at(100))), 1);
  const critical = seenAlerts([alert('verdicts_slow', 'critical')]);
  assert.equal(
    newAlerts(critical, [alert('verdicts_slow', 'warning')]).length,
    0,
  );
});

test('waiting questions lead to their contest desk, or to the contests', () => {
  const to = (contest_id: number | null) =>
    alertTarget({ kind: 'questions_waiting', contest_id }, '/ops');
  assert.equal(to(4), '/contests/4/qa');
  assert.equal(to(null), '/contests');
  assert.equal(
    alertTarget({ kind: 'technical_reports', contest_id: null }, '/ops'),
    '/admin/system?tab=issues&kind=report&open=1&window=1440',
  );
});

test('another worker going offline is news; a stream of dead letters is once', () => {
  const at = (minutes: number) => new Date(minutes * 60_000).toISOString();
  const news = (kind: OpsAlert['kind'], was: number, now: number) =>
    newAlerts(seenAlerts([alert(kind, 'warning', at(was))]), [
      alert(kind, 'warning', at(now)),
    ]).length;
  assert.equal(news('workers_offline', 5, 6), 1);
  assert.equal(news('dead_letters', 5, 15), 0);
  assert.equal(news('dead_letters', 5, 16), 1);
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
