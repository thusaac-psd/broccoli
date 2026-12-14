import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  FIRST_RETRY_MS,
  FIRST_WAIT_MS,
  type Issue,
  IssueReports,
  MOST_WAITING,
  type Sent,
} from './issue-reports.ts';

function harness(answer: () => Sent = () => 'sent') {
  let now = 0;
  const sent: Issue[] = [];
  const reports = new IssueReports(
    async (issue) => {
      const result = answer();
      if (result === 'sent') sent.push(issue);
      return result;
    },
    () => now,
  );
  return {
    reports,
    sent,
    advance: async (ms: number) => {
      now += ms;
      await reports.tick();
    },
  };
}

const feed: Issue = { condition: 'feed', summary: 'board 503' };

test('a standing condition is reported once, however often it is raised', async () => {
  const { reports, sent, advance } = harness();
  for (let i = 0; i < 5; i += 1) {
    reports.raise(feed);
    await advance(1_000);
  }
  assert.equal(sent.length, 1);
});

test('a flapping condition is reported again only after a wait that doubles', async () => {
  const { reports, sent, advance } = harness();
  // Down and up every 2 seconds for ten minutes.
  for (let t = 0; t < 600_000; t += 2_000) {
    if ((t / 2_000) % 2 === 0) reports.raise(feed);
    else reports.clear('feed');
    await advance(2_000);
  }
  // At 0, 30 s, 90 s, 210 s and 450 s: five reports, not 150.
  assert.equal(sent.length, 5);
});

test('a condition raised during its wait is reported when the wait ends, if it still stands', async () => {
  const { reports, sent, advance } = harness();
  reports.raise(feed);
  await advance(0);
  reports.clear('feed');
  reports.raise(feed);
  await advance(FIRST_WAIT_MS - 1);
  assert.equal(sent.length, 1);
  await advance(1);
  assert.equal(sent.length, 2);

  reports.clear('feed');
  reports.raise(feed);
  reports.clear('feed');
  await advance(10 * FIRST_WAIT_MS);
  assert.equal(sent.length, 2, 'cleared before its wait ended');
});

test('a report that does not go through is tried again with backoff, and the queue is bounded', async () => {
  let up = false;
  const { reports, sent, advance } = harness(() => (up ? 'sent' : 'retry'));
  reports.once({ condition: 'crash', summary: 'TypeError' });
  await advance(0);
  await advance(FIRST_RETRY_MS - 1);
  assert.equal(sent.length, 0);
  up = true;
  await advance(1);
  assert.equal(sent.length, 1);

  up = false;
  for (let i = 0; i < MOST_WAITING + 5; i += 1) {
    reports.once({ condition: `c${i}`, summary: 'x' });
  }
  assert.equal(reports.waiting().length, MOST_WAITING);
  assert.equal(reports.waiting()[0]?.condition, 'c5');
});

test('a send that throws is tried again, not lost', async () => {
  let calls = 0;
  let now = 0;
  const reports = new IssueReports(
    async () => {
      calls += 1;
      if (calls === 1) throw new Error('offline');
      return 'sent';
    },
    () => now,
  );
  reports.once({ condition: 'crash', summary: 'x' });
  await reports.tick();
  now += FIRST_RETRY_MS;
  await reports.tick();
  assert.equal(calls, 2);
  assert.equal(reports.waiting().length, 0);
});
