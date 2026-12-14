import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Coalescer } from './coalesce.ts';

function gate() {
  let open: () => void = () => {};
  const promise = new Promise<void>((resolve) => {
    open = resolve;
  });
  return { promise, open };
}

test('a burst of requests costs at most one read after the running one', async () => {
  const gates = [gate(), gate()];
  let reads = 0;
  const coalescer = new Coalescer(async () => {
    const current = gates[reads] ?? gate();
    reads += 1;
    await current.promise;
  });
  coalescer.request();
  for (let i = 0; i < 10; i++) coalescer.request();
  assert.equal(reads, 1);
  gates[0].open();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(reads, 2);
  gates[1].open();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(reads, 2);
  coalescer.request();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(reads, 3);
});

test('a failed read does not stop the next', async () => {
  let reads = 0;
  const coalescer = new Coalescer(async () => {
    reads += 1;
    throw new Error('down');
  });
  coalescer.request();
  await new Promise((resolve) => setTimeout(resolve, 0));
  coalescer.request();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(reads, 2);
});
