import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import { showOf } from '../feed/show-fixture.ts';
import type { Auto, Shot, Show } from '../feed/types.ts';
import type { SuggestionsState } from '../suggestions/suggestions.ts';
import { AUTO_FROM, autoState } from './auto.ts';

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

const NOW = 1_000_000;
const stateOf = (show: Show | null, list: SuggestionsState | null = live) =>
  autoState(show, list, NOW).state;

test('Auto is off without a driver, and pinned while the shot is pinned', () => {
  assert.equal(stateOf(null), 'off');
  assert.equal(stateOf(autoShow({ driver: null })), 'off');
  assert.equal(stateOf(autoShow({ paused: true })), 'pinned');
  assert.equal(stateOf(autoShow()), 'on');
});

test('Auto waits while the suggestions have stopped or never came', () => {
  for (const list of [
    { state: 'stopped', sinceMs: 7_000 },
    { state: 'never' },
    null,
  ] as const) {
    assert.equal(stateOf(autoShow(), list), 'suggestions');
  }
});

test('Auto waits while the frame is held, and on a scene it never leaves', () => {
  assert.equal(stateOf({ ...autoShow(), held: true }), 'held');
  const slate: Shot = { scene: 'slate', params: { slate: 1 } };
  assert.equal(stateOf({ ...autoShow(), program: slate }), 'scene');
});

test('Auto keeps quiet for a time after a move by hand, and says how long', () => {
  const moved = { ...autoShow(), manual_at_ms: NOW - 5_000 };
  assert.deepEqual(autoState(moved, live, NOW), {
    state: 'quiet',
    leftMs: 15_000,
  });
  assert.equal(autoState(moved, live, NOW + 15_000).state, 'on');
});

test('the scenes Auto leaves are the server’s', () => {
  const rust = readFileSync(
    new URL('../../../src/show.rs', import.meta.url),
    'utf8',
  );
  const list = /pub const AUTO_FROM: &\[&str\] = &\[([^\]]*)\];/.exec(
    rust,
  )![1]!;
  assert.deepEqual(
    [...list.matchAll(/"([^"]+)"/g)].map((match) => match[1]),
    AUTO_FROM,
  );
});
