import assert from 'node:assert/strict';
import { test } from 'node:test';

import { showOf } from '../feed/show-fixture.ts';
import type { Auto, Shot, Show } from '../feed/types.ts';
import type { SuggestionsState } from '../suggestions/suggestions.ts';
import { autoState } from './auto.ts';

const board: Shot = { scene: 'board', params: {} };
const live: SuggestionsState = { state: 'live', list: [] };

function autoShow(auto: Partial<Auto> = {}): Show {
  return showOf({
    version: 3,
    program: board,
    preview: board,
    auto: {
      driver: { by: 'dana', on_at_ms: 0 },
      paused: false,
      own: null,
      last: null,
      ...auto,
    },
  });
}

test('Auto is off without a driver, and pinned while the shot is pinned', () => {
  assert.equal(autoState(null, live), 'off');
  assert.equal(autoState(autoShow({ driver: null }), live), 'off');
  assert.equal(autoState(autoShow({ paused: true }), live), 'pinned');
  assert.equal(autoState(autoShow(), live), 'on');
});

test('Auto waits while the suggestions have stopped or never came', () => {
  assert.equal(
    autoState(autoShow(), { state: 'stopped', sinceMs: 7_000 }),
    'waiting',
  );
  assert.equal(autoState(autoShow(), { state: 'never' }), 'waiting');
  assert.equal(autoState(autoShow(), null), 'waiting');
});
