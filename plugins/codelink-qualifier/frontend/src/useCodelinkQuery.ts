import { usePluginApi } from '@broccoli/web-sdk/api';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import { keepPreviousData } from '@tanstack/react-query';

import type { ContestInfoResponse } from './types';

/** The Codelink route of a contest: `endpoint`, asked with `params`. */
export function codelinkPath(
  contestId: number,
  endpoint: 'info' | 'standings',
  params = '',
) {
  return `/api/plugins/codelink-qualifier/contests/${contestId}/${endpoint}${
    params ? `?${params}` : ''
  }`;
}

export function useCodelinkQuery<T extends ContestInfoResponse>(
  contestId: number | undefined,
  endpoint: 'info' | 'standings',
  autoRefresh = true,
  params = '',
) {
  const api = usePluginApi('codelink-qualifier');
  return useLiveQuery<T>({
    queryKey: [`codelink-qualifier-${endpoint}`, contestId, params],
    enabled: !!contestId,
    queryFn: () => api.get<T>(codelinkPath(contestId!, endpoint, params)),
    // Another page or ranking keeps the board on screen until it arrives.
    placeholderData: keepPreviousData,
    // Polling starts after the server supplies this contest's interval. Zero
    // disables it. Continuing across phase changes includes queued judgements.
    pace: (data) => {
      const seconds = data?.scoreboard_refresh_seconds;
      return autoRefresh && seconds ? seconds * 1000 : false;
    },
    live: {
      pollOnly:
        'the organizer sets how often the board refreshes (scoreboard_refresh_seconds)',
    },
  });
}
