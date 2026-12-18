import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  type Served,
  STALE_MS,
  type Suggestion,
  suggestionsState,
  suggestionTeam,
} from './suggestions.ts';

const suggestion = (id: string, team = 7): Suggestion => ({
  id,
  shot: { scene: 'team', params: { team } },
  reason: { key: 'new-leader', team },
  stakes: 'high',
  expires_at_seconds: 600,
});

const served = (heard: number | null, list: Suggestion[] = []): Served => ({
  version: 1,
  stale: false,
  heard_ms_ago: heard,
  engine: 'broccoli-feeds/0.1.0',
  list,
});

test('the list stands until no post for six seconds, on the reader’s own timer', () => {
  const list = [suggestion('a')];
  assert.deepEqual(suggestionsState(served(1_000, list), 0, 0), {
    state: 'live',
    list,
  });
  // No read since: the timer alone moves it to stopped.
  assert.deepEqual(suggestionsState(served(1_000, list), 0, STALE_MS), {
    state: 'stopped',
    sinceMs: STALE_MS + 1_000,
  });
  assert.equal(suggestionsState(served(1_000, list), 0, 4_999)?.state, 'live');
});

test('a list studio calls stale is stopped, and none ever posted is never', () => {
  assert.equal(
    suggestionsState({ ...served(9_000), stale: true }, 0, 0)?.state,
    'stopped',
  );
  assert.deepEqual(suggestionsState(served(null), 0, 60_000), {
    state: 'never',
  });
  assert.equal(suggestionsState(null, 0, 0), null);
});

test('a reader shows five at most, in the order served', () => {
  const list = ['a', 'b', 'c', 'd', 'e', 'f'].map((id) => suggestion(id));
  const state = suggestionsState(served(0, list), 0, 0);
  assert.deepEqual(state?.state === 'live' ? state.list.map((s) => s.id) : [], [
    'a',
    'b',
    'c',
    'd',
    'e',
  ]);
});

test('a suggestion’s team is its shot’s, else its reason’s', () => {
  assert.equal(suggestionTeam(suggestion('a', 9)), 9);
  assert.equal(
    suggestionTeam({
      ...suggestion('b'),
      shot: { scene: 'first-solve', params: { problem: 'C' } },
      reason: { key: 'first-solve', team: 4, problem: 'C' },
    }),
    4,
  );
  assert.equal(
    suggestionTeam({
      ...suggestion('c'),
      shot: { scene: 'board', params: {} },
      reason: { key: 'freeze-soon', minutes: 5 },
    }),
    null,
  );
});
