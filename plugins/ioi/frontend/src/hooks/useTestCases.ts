/**
 * Fetches every test case of a problem from the platform API.
 */
import { useApiClient } from '@broccoli/web-sdk/api';
import type { TestCaseSummary } from '@broccoli/web-sdk/problem';
import { useCallback, useEffect, useState } from 'react';

export function useTestCases(problemId: number | undefined) {
  const apiClient = useApiClient();
  const [testCases, setTestCases] = useState<TestCaseSummary[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const fetchTestCases = useCallback(async () => {
    if (!problemId) return;
    setLoading(true);
    setError(null);
    try {
      // The subtask editor assigns every test case, so it reads them all,
      // a page at a time.
      const all: TestCaseSummary[] = [];
      for (let page = 1; ; page++) {
        const { data, error } = await apiClient.GET(
          '/problems/{id}/test-cases',
          {
            params: {
              path: { id: problemId },
              query: { page, per_page: 100 },
            },
          },
        );
        if (error) throw error;
        all.push(...data.data);
        if (page >= data.pagination.total_pages) break;
      }
      setTestCases(all);
    } catch (e) {
      setError(e);
    } finally {
      setLoading(false);
    }
  }, [apiClient, problemId]);

  useEffect(() => {
    fetchTestCases();
  }, [fetchTestCases]);

  return { testCases, loading, error, refetch: fetchTestCases };
}
