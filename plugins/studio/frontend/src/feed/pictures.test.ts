import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  PICTURE_RETRY_MAX_MS,
  PICTURE_RETRY_MS,
  PictureCache,
  pictureHashes,
  PICTURES_AT_ONCE,
} from './pictures.ts';

/** A loader whose loads the test settles one by one. */
function loader() {
  const pending = new Map<
    string,
    { resolve: (b: Blob) => void; reject: () => void }
  >();
  const calls: string[] = [];
  return {
    calls,
    pending,
    load: (hash: string) =>
      new Promise<Blob>((resolve, reject) => {
        calls.push(hash);
        pending.set(hash, { resolve, reject: () => reject(new Error('x')) });
      }),
  };
}

const settle = () => new Promise((resolve) => setImmediate(resolve));

test('pictures load a few at a time, each once, and stay', async () => {
  const l = loader();
  let changes = 0;
  const revoked: string[] = [];
  let now = 0;
  const cache = new PictureCache({
    load: l.load,
    toUrl: (blob) => `blob:${(blob as unknown as { hash: string }).hash}`,
    revoke: (url) => revoked.push(url),
    onChange: () => (changes += 1),
    now: () => now,
  });
  const hashes = ['a', 'b', 'c', 'd', 'e', 'f'];
  cache.want(hashes);
  cache.want(hashes);
  assert.equal(l.calls.length, PICTURES_AT_ONCE);

  l.pending.get('a')!.resolve({ hash: 'a' } as unknown as Blob);
  l.pending.get('b')!.reject();
  await settle();
  assert.equal(cache.url('a'), 'blob:a');
  assert.equal(cache.url('b'), null);
  // One picture arrived and one began to fail.
  assert.equal(changes, 2);
  assert.deepEqual(l.calls, ['a', 'b', 'c', 'd', 'e', 'f']);

  // A failed picture is asked for again once its wait is over and a slot
  // frees; a loaded one never is.
  now = PICTURE_RETRY_MS;
  cache.want(['a', 'b']);
  assert.deepEqual(l.calls.slice(6), []);
  l.pending.get('c')!.resolve({ hash: 'c' } as unknown as Blob);
  await settle();
  assert.deepEqual(l.calls.slice(6), ['b']);

  cache.close();
  assert.deepEqual(revoked, ['blob:a', 'blob:c']);
  l.pending.get('d')!.resolve({ hash: 'd' } as unknown as Blob);
  await settle();
  assert.equal(cache.url('d'), null);
});

test('a board names each picture once, logos first', () => {
  assert.deepEqual(
    [
      ...pictureHashes([
        { logo_hash: 'l1', photo_hash: 'p1' },
        { logo_hash: 'l1' },
        { logo_hash: 'l2', photo_hash: 'p2' },
        {},
      ]),
    ],
    ['l1', 'l2', 'p1', 'p2'],
  );
});

/** A loader that fails every picture at once, with `status`. */
function failing(status: number | null) {
  const calls: string[] = [];
  return {
    calls,
    load: (hash: string) => {
      calls.push(hash);
      return Promise.reject(
        status === null ? new TypeError('unreached') : { status },
      );
    },
  };
}

test('a picture that fails is asked for again less often each time, never past the longest wait', async () => {
  const l = failing(503);
  let now = 0;
  const cache = new PictureCache({
    load: l.load,
    toUrl: () => 'blob:x',
    revoke: () => {},
    onChange: () => {},
    now: () => now,
  });
  // Each board read asks for every picture it names.
  const tries: number[] = [];
  for (now = 0; now <= 10 * 60_000; now += 2_000) {
    const before = l.calls.length;
    cache.want(['a']);
    await settle();
    if (l.calls.length > before) tries.push(now);
  }
  const waits = tries.slice(1).map((at, i) => at - tries[i]!);
  assert.equal(waits[0], PICTURE_RETRY_MS);
  for (const [i, wait] of waits.entries()) {
    if (i > 0) assert.ok(wait >= waits[i - 1]!, `wait ${i} shrank`);
    assert.ok(wait <= PICTURE_RETRY_MAX_MS, `wait ${i} is ${wait} ms`);
  }
  assert.equal(waits[waits.length - 1], PICTURE_RETRY_MAX_MS);
  // Ten minutes of reads every 2 s: a handful of tries, not 300.
  assert.ok(tries.length < 20, `${tries.length} tries`);
});

test('the pictures that fail are told by count and status until they load', async () => {
  let answer: number | null | 'ok' = 503;
  const calls: string[] = [];
  let now = 0;
  let changes = 0;
  const cache = new PictureCache({
    load: (hash) => {
      calls.push(hash);
      const a = answer;
      return a === 'ok'
        ? Promise.resolve({ hash } as unknown as Blob)
        : Promise.reject(a === null ? new TypeError('x') : { status: a });
    },
    toUrl: (blob) => `blob:${(blob as unknown as { hash: string }).hash}`,
    revoke: () => {},
    onChange: () => (changes += 1),
    now: () => now,
  });
  assert.equal(cache.failing(), null);
  cache.want(['a', 'b']);
  await settle();
  answer = null;
  cache.want(['c']);
  await settle();
  assert.equal(cache.failing(), '3 team pictures fail: 503 ×2 · unreached ×1');
  // A failure that changes what is told is a change the screen hears of.
  assert.ok(changes >= 2);
  answer = 'ok';
  now = PICTURE_RETRY_MS;
  cache.want(['a', 'b', 'c']);
  await settle();
  assert.equal(cache.url('a'), 'blob:a');
  assert.equal(cache.failing(), null);
});

test('a failed picture the board no longer names is no longer told as failing', async () => {
  const l = failing(503);
  let changes = 0;
  const cache = new PictureCache({
    load: l.load,
    toUrl: () => 'blob:x',
    revoke: () => {},
    onChange: () => (changes += 1),
    now: () => 0,
  });
  cache.want(['a', 'b'], { every: true });
  await settle();
  assert.equal(cache.failing(), '2 team pictures fail: 503 ×2');
  const told = changes;
  // The team's picture was replaced: the board names `c` in place of `b`.
  cache.want(['a', 'c'], { every: true });
  await settle();
  assert.equal(cache.failing(), '2 team pictures fail: 503 ×2');
  cache.want(['a'], { every: true });
  assert.equal(cache.failing(), '1 team picture fails: 503 ×1');
  assert.ok(changes > told);
  cache.want([], { every: true });
  assert.equal(cache.failing(), null);
  // A list that names only some of what is wanted forgets nothing.
  cache.want(['d']);
  await settle();
  cache.want(['e']);
  await settle();
  assert.equal(cache.failing(), '2 team pictures fail: 503 ×2');
});
