import { useLiveQuery } from '@broccoli/web-sdk/live';

import { usePrintApi } from './usePrintApi';

/**
 * The stations, their printers' health and what each printed for
 * `contestId`, read again every 10 seconds.
 */
export function useStations(contestId: number) {
  const api = usePrintApi();
  return useLiveQuery({
    queryKey: ['print', 'stations', contestId],
    queryFn: () => api.listStations(contestId),
    pace: 10_000,
    live: {
      pollOnly:
        "a station's last heartbeat ages with time, which no event tells",
    },
  });
}
