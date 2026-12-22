import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Danmaku } from '../feed/types.ts';
import { agentState } from './state.ts';

const base: Danmaku = {
  enabled: true,
  has_token: true,
  agent: null,
  lost: false,
  seen_at_ms: null,
  messages: [],
};

const agent = { connected: true, room_id: null, anchor: null, error: null };

test('the agent reads as waiting, live, failing or lost', () => {
  assert.equal(agentState(base), 'waiting');
  assert.equal(
    agentState({ ...base, agent: { ...agent, room_id: 7 } }),
    'live',
  );
  assert.equal(
    agentState({
      ...base,
      agent: {
        ...agent,
        connected: false,
        error: 'Bilibili does not take the 身份码',
      },
    }),
    'failing',
  );
  // Silence outranks what the agent last said.
  assert.equal(agentState({ ...base, lost: true, agent }), 'lost');
});
