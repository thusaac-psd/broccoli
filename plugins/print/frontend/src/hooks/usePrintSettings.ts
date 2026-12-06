import { useQuery } from '@tanstack/react-query';

import { usePrintApi } from './usePrintApi';

/**
 * What the contest's print settings let a contestant do. Both stay false
 * while they load, and when they cannot be read, so no Print button shows
 * where printing is off.
 */
export function usePrintSettings(contestId: number | undefined) {
  const api = usePrintApi();
  const query = useQuery({
    queryKey: ['print', 'settings', contestId],
    queryFn: () => api.contestSettings(contestId as number),
    enabled: contestId !== undefined,
    staleTime: 60_000,
  });
  return {
    enabled: query.data?.enabled === true,
    allowArbitrary: query.data?.allow_arbitrary === true,
  };
}
