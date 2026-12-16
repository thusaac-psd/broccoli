import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';

import { useStudioApi } from '../console/api.ts';

/** How often danmaku is read: what arrives is announced, but the agent's
    state and its silence are not. */
const DANMAKU_POLL_MS = 5_000;

export const danmakuKey = (contestId: number) =>
  ['studio', String(contestId), 'danmaku'] as const;

/** Danmaku for the contest, kept current. */
export function useDanmaku(contestId: number) {
  const studio = useStudioApi(contestId);
  return useLiveQuery({
    queryKey: danmakuKey(contestId),
    queryFn: studio.danmaku,
    pace: DANMAKU_POLL_MS,
    live: {
      channel: contestChannel(contestId),
      topics: 'studio.danmaku',
      spreadMs: 0,
      livePace: null,
    },
  });
}
