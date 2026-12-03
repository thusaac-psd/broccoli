import assert from 'node:assert/strict';
import { test } from 'node:test';

import { backoffDelay, untilVisible } from './backoff.ts';

const policy = { baseMs: 1_000, maxMs: 5_000 };

test('the delay doubles from the base up to the cap', () => {
  assert.deepEqual(
    [0, 1, 2, 3, 10].map((retry) => backoffDelay(retry, policy)),
    [1_000, 2_000, 4_000, 5_000, 5_000],
  );
});

test('jitter keeps the delay in the upper half of the window', () => {
  assert.equal(
    backoffDelay(2, policy, () => 0),
    2_000,
  );
  assert.equal(
    backoffDelay(2, policy, () => 1),
    4_000,
  );
});

function fakeDocument(state: 'visible' | 'hidden') {
  const listeners = new Set<() => void>();
  return {
    visibilityState: state as DocumentVisibilityState,
    addEventListener: (_: string, listener: () => void) =>
      listeners.add(listener),
    removeEventListener: (_: string, listener: () => void) =>
      listeners.delete(listener),
    show() {
      this.visibilityState = 'visible';
      listeners.forEach((listener) => listener());
    },
    listeners,
  };
}

test('a hidden page waits until it is shown, a visible one not at all', async () => {
  const visible = fakeDocument('visible');
  await untilVisible(undefined, visible as never);

  const hidden = fakeDocument('hidden');
  let resolved = false;
  const waiting = untilVisible(undefined, hidden as never).then(() => {
    resolved = true;
  });
  await Promise.resolve();
  assert.equal(resolved, false);
  hidden.show();
  await waiting;
  assert.equal(resolved, true);
  assert.equal(hidden.listeners.size, 0);
});

test('a wait for a hidden page ends when its signal aborts', async () => {
  const hidden = fakeDocument('hidden');
  const controller = new AbortController();
  const waiting = untilVisible(controller.signal, hidden as never);
  controller.abort();
  await waiting;
  assert.equal(hidden.listeners.size, 0);
});
