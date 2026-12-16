import type { Danmaku } from '../feed/types.ts';

/** How the agent stands, as setup and the console say it: no agent has
    posted yet, it is live in the room, it says why it is not, or it has
    gone silent. */
export type AgentState = 'waiting' | 'live' | 'failing' | 'lost';

export function agentState(danmaku: Danmaku): AgentState {
  if (danmaku.lost) return 'lost';
  const agent = danmaku.agent;
  if (!agent) return 'waiting';
  if (agent.connected) return 'live';
  return agent.error ? 'failing' : 'waiting';
}
