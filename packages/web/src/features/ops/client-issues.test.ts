import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  ClientIssueTracker,
  contestOfPage,
  describeRequest,
  OFFLINE_REPORT_MS,
  PENDING_LIMIT,
  RESEND_AFTER_MS,
  STEPS,
  STEPS_WINDOW_MS,
} from './client-issues.ts';

test('a request reads as its method and path, numbers made ids, base and query dropped', () => {
  assert.equal(
    describeRequest(
      'post',
      'http://host/api/v1/problems/12/submissions?q=secret',
      '/api/v1',
    ),
    'POST /problems/:id/submissions',
  );
  assert.equal(
    describeRequest('GET', '/api/v1/contests/3', '/api/v1/'),
    'GET /contests/:id',
  );
});

test('the contest of a page comes from its path', () => {
  assert.equal(contestOfPage('/contests/7/problems/2'), 7);
  assert.equal(contestOfPage('/contests/7'), 7);
  assert.equal(contestOfPage('/problems/7'), undefined);
});

test('a server error is reported once a minute per request and status class', () => {
  const t = new ClientIssueTracker();
  t.requestSettled('POST /x', 502, '/p', 0);
  t.requestSettled('POST /x', 503, '/p', 1000);
  assert.deepEqual(
    t.takePending().map((i) => [i.kind, i.detail.status]),
    [['request_failed', 502]],
  );
  t.requestSettled('POST /x', 502, '/p', RESEND_AFTER_MS);
  assert.equal(t.takePending().length, 1, 'reported again after a minute');
  t.requestSettled('POST /x', 404, '/p', RESEND_AFTER_MS * 3);
  assert.equal(
    t.takePending().length,
    0,
    'a client error is not the server failing',
  );
});

test('a stretch without the server is reported once it answers again', () => {
  const t = new ClientIssueTracker();
  t.requestSettled('GET /a', null, '/p', 0);
  t.requestSettled('GET /a', null, '/p', 2000);
  assert.equal(t.takePending().length, 0, 'nothing can be sent while offline');
  t.requestSettled('GET /a', 200, '/p', OFFLINE_REPORT_MS + 1000);
  const [lost, ...rest] = t.takePending();
  assert.equal(rest.length, 0);
  assert.equal(lost?.kind, 'connection_lost');
  assert.equal(lost?.detail.offline_secs, 6);
});

test('a blip shorter than the threshold is not a lost connection', () => {
  const t = new ClientIssueTracker();
  t.requestSettled('GET /a', null, '/p', 0);
  t.requestSettled('GET /a', 200, '/p', OFFLINE_REPORT_MS - 1);
  assert.equal(t.takePending().length, 0);
});

test('a report attaches the steps that led up to it, oldest first', () => {
  const t = new ClientIssueTracker();
  t.navigated('/problems/1', 0);
  t.navigated('/problems/1', 500);
  t.clicked({ kind: 'field', label: 'Message' }, 1000);
  t.clicked({ kind: 'click', label: 'Submit' }, 2000);
  t.requestSettled('POST /a', 422, '/p', 2100);
  t.requestSettled('GET /b', 200, '/p', 2200);
  t.requestSettled('GET /a', null, '/p', 3000);
  t.requestSettled('GET /a', null, '/p', 4000);
  t.crashed('boom', undefined, '/p', 5000);
  const report = t.report('it froze', '/p', t.steps(10_000));
  assert.equal(report.kind, 'report');
  assert.deepEqual(report.detail.steps, [
    { kind: 'navigate', label: '/problems/1', secs_ago: 10 },
    { kind: 'field', label: 'Message', secs_ago: 9 },
    { kind: 'click', label: 'Submit', secs_ago: 8 },
    { kind: 'request_failed', label: 'POST /a', status: 422, secs_ago: 8 },
    {
      kind: 'request_failed',
      label: 'GET /a',
      status: null,
      times: 2,
      secs_ago: 6,
    },
    { kind: 'crash', label: 'boom', secs_ago: 5 },
  ]);
});

test('steps are kept only so long, so many, and never past the user', () => {
  const t = new ClientIssueTracker();
  t.navigated('/old', 0);
  for (let i = 0; i < STEPS + 5; i++) {
    t.clicked({ kind: 'click', label: `b${i}` }, STEPS_WINDOW_MS + i);
  }
  const steps = t.steps(STEPS_WINDOW_MS + 100);
  assert.equal(steps.length, STEPS);
  assert.equal(steps.at(-1)?.label, `b${STEPS + 4}`);
  assert.ok(steps.every((s) => s.label !== '/old'));
  t.forgetSteps();
  assert.deepEqual(t.steps(STEPS_WINDOW_MS + 100), []);
});

test('issues the server did not take are given back, ahead of newer ones and within the limit', () => {
  const t = new ClientIssueTracker();
  t.requestSettled('POST /a', 502, '/p', 0);
  const unsent = t.takePending();
  t.requestSettled('POST /b', 502, '/p', 1000);
  t.giveBack(unsent);
  assert.deepEqual(
    t.takePending().map((i) => i.detail.request),
    ['POST /a', 'POST /b'],
  );
  t.giveBack(Array.from({ length: PENDING_LIMIT + 5 }, () => unsent[0]!));
  assert.equal(t.takePending().length, PENDING_LIMIT);
});

test('a minor error is a step of a report, never a crash sent to operators', () => {
  const t = new ClientIssueTracker();
  t.erredMinor('Script error.', 0);
  assert.equal(t.takePending().length, 0);
  assert.deepEqual(
    t.steps(1000).map((s) => [s.kind, s.label]),
    [['crash', 'Script error.']],
  );
});
