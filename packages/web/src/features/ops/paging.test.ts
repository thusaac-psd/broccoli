import assert from 'node:assert/strict';
import { test } from 'node:test';

import { QueryClient, QueryObserver } from '@tanstack/react-query';

import { LIVE_LIST } from './paging.ts';

/** The queue as the server answers it for one phase: what is judging now. */
type Answer = { phase: string; running: number };

test('a filter switched back to shows the latest counts, not its cached ones', async (t) => {
  // The app's own default: an answer is fresh for 30 seconds.
  const client = new QueryClient({
    defaultOptions: { queries: { staleTime: 30_000, retry: false } },
  });
  t.after(() => client.clear());
  let running = 1;
  const options = (phase: string) => ({
    ...LIVE_LIST,
    queryKey: ['ops', 'queue', phase] as const,
    queryFn: async (): Promise<Answer> => ({ phase, running }),
  });
  const observer = new QueryObserver<Answer>(client, options('waiting'));
  const shown: Answer[] = [];
  const settled = () =>
    new Promise<void>((resolve) => {
      const stop = observer.subscribe((result) => {
        if (result.data) shown.push(result.data);
        if (result.isSuccess && !result.isFetching) {
          stop();
          resolve();
        }
      });
      const now = observer.getCurrentResult();
      if (now.isSuccess && !now.isFetching) {
        stop();
        resolve();
      }
    });
  // A person's next click comes after the page has handled the last one.
  const nextClick = () => new Promise((resolve) => setTimeout(resolve, 0));

  // On Waiting, one submission is being judged.
  await settled();
  // It finishes; the next tab reads that.
  running = 0;
  observer.setOptions(options('running'));
  await settled();
  await nextClick();
  // Back on Waiting, nothing may show it as judging again.
  shown.length = 0;
  observer.setOptions(options('waiting'));
  shown.push(observer.getCurrentResult().data as Answer);
  await settled();

  assert.ok(shown.length > 0);
  assert.deepEqual(
    shown.filter((a) => a.running !== 0),
    [],
    'a cached answer from before the submission finished was shown',
  );
  assert.deepEqual(observer.getCurrentResult().data, {
    phase: 'waiting',
    running: 0,
  });
});
