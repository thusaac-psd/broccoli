import assert from 'node:assert/strict';
import { test } from 'node:test';

import { PictureCache, pictureHashes, PICTURES_AT_ONCE } from './pictures.ts';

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
  const cache = new PictureCache({
    load: l.load,
    toUrl: (blob) => `blob:${(blob as unknown as { hash: string }).hash}`,
    revoke: (url) => revoked.push(url),
    onChange: () => (changes += 1),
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
  assert.equal(changes, 1);
  assert.deepEqual(l.calls, ['a', 'b', 'c', 'd', 'e', 'f']);

  // A failed picture is asked for again once a slot frees; a loaded one
  // never is.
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
