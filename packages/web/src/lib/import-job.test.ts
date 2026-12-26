import assert from 'node:assert/strict';
import { test } from 'node:test';

import { type ApiClient, RequestError } from '@broccoli/web-sdk/api';

import {
  awaitImportJob,
  FAILED_LOOKS_MAX,
  type ImportJob,
} from './import-job.ts';

function job(status: string, result: unknown = null): ImportJob {
  return {
    id: 1,
    status,
    progress: { done: 0, total: 1 },
    result,
    error: null,
  } as unknown as ImportJob;
}

const RESULT = { kind: 'test_cases', created: 3 };

/** A client whose looks at the job answer `looks` in turn, the last again. */
function client(looks: (() => Promise<unknown>)[]) {
  let asked = 0;
  return {
    api: {
      GET: () => looks[Math.min(asked++, looks.length - 1)](),
    } as unknown as Pick<ApiClient, 'GET'>,
    asked: () => asked,
  };
}

const waits = () => {
  const slept: number[] = [];
  return {
    slept,
    sleep: async (ms: number) => {
      slept.push(ms);
    },
  };
};

const lost = () => Promise.reject(RequestError.network());
const refused =
  (status: number, retryAfterMs: number | null = null) =>
  () =>
    Promise.resolve({
      error: RequestError.fromBody(status, undefined, retryAfterMs),
    });

test('a look that gets no answer or a server failure is taken again', async () => {
  const { api } = client([
    lost,
    refused(500),
    refused(503, 9_000),
    () => Promise.resolve({ data: job('done', RESULT) }),
  ]);
  const { sleep, slept } = waits();
  const answer = await awaitImportJob(
    api,
    { data: job('queued') },
    'test_cases',
    { sleep },
  );
  assert.deepEqual(answer, { data: RESULT });
  // The server's Retry-After is the soonest it is asked again.
  assert.deepEqual(slept, [300, 600, 1200, 9_000]);
});

test('a job that cannot be looked at is lost, not failed, after bounded looks', async () => {
  const { api, asked } = client([lost]);
  const { sleep } = waits();
  const answer = await awaitImportJob(
    api,
    { data: job('running') },
    'test_cases',
    { sleep },
  );
  assert.equal(answer.lost, true);
  assert.equal(answer.data, undefined);
  assert.equal(asked(), FAILED_LOOKS_MAX);
});

test('looks that answer in between start the count over', async () => {
  const looks = Array.from({ length: FAILED_LOOKS_MAX - 1 }, () => lost);
  const running = () => Promise.resolve({ data: job('running') });
  const done = () => Promise.resolve({ data: job('done', RESULT) });
  const { api } = client([...looks, running, ...looks, done]);
  const { sleep } = waits();
  const answer = await awaitImportJob(
    api,
    { data: job('running') },
    'test_cases',
    { sleep },
  );
  assert.deepEqual(answer, { data: RESULT });
});

test('a look the server refuses is not repeated', async () => {
  const { api, asked } = client([refused(404)]);
  const { sleep } = waits();
  const answer = await awaitImportJob(
    api,
    { data: job('running') },
    'test_cases',
    { sleep },
  );
  assert.equal(answer.lost, true);
  assert.equal(asked(), 1);
});
