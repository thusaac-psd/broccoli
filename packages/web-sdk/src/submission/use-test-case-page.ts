import { useApiClient } from '@/api';
import { useLiveQuery } from '@/live/use-live';
import { fetchTestCasePage } from '@/submission/fetch-test-case-page';
import { submissionViewKeys } from '@/submission/query-keys';

export function useTestCasePage({
  submissionId,
  judgementId,
  page = 1,
  testCaseIds,
  resultId,
  fullOutput = false,
  enabled = true,
  live = false,
}: {
  submissionId: number;
  judgementId?: number | null;
  page?: number;
  testCaseIds?: number[];
  resultId?: number;
  fullOutput?: boolean;
  enabled?: boolean;
  live?: boolean;
}) {
  const api = useApiClient();
  const ids = testCaseIds?.join(',');
  return useLiveQuery({
    queryKey: submissionViewKeys.testCases(
      submissionId,
      judgementId,
      page,
      ids,
      resultId,
      fullOutput,
      live,
    ),
    enabled: enabled && (!testCaseIds || testCaseIds.length > 0),
    pace: live ? 1000 : false,
    live: {
      pollOnly: 'test cases finish one by one, which the stream does not tell',
    },
    queryFn: ({ signal }) =>
      fetchTestCasePage(
        api,
        submissionId,
        judgementId,
        {
          page,
          per_page: 20,
          test_case_ids: ids,
          result_id: resultId,
          full_output: fullOutput,
        },
        signal,
      ),
  });
}
