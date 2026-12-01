import assert from 'node:assert/strict';
import { test } from 'node:test';

import { storedTextOf, storedTextStateKey } from './stored-text.ts';

test('a stored body missing from storage has no text and says so', () => {
  const missing = { state: 'missing_from_storage' } as const;
  assert.equal(storedTextOf(missing), undefined);
  assert.equal(storedTextStateKey(missing), 'storage.missingFromStorage');
});

test('a binary body has no text and says it is binary', () => {
  const binary = { state: 'binary' } as const;
  assert.equal(storedTextOf(binary), undefined);
  assert.equal(storedTextStateKey(binary), 'storage.binary');
});

test('a text body is its text, even when empty', () => {
  assert.equal(storedTextOf({ state: 'text', text: '' }), '');
  assert.equal(storedTextStateKey({ state: 'text', text: '3' }), null);
  assert.equal(storedTextOf(null), undefined);
});
