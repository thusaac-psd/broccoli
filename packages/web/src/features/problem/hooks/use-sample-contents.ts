import { useApiClient } from '@broccoli/web-sdk/api';
import { useQueries, useQueryClient } from '@tanstack/react-query';

import { fetchSampleCase } from '../api/problem-scope';
import type { SampleContent, SampleContentMap } from '../utils/sample-contents';

/** The largest sample file shown on the page; a larger one is a download. */
const INLINE_SAMPLE_MAX_SIZE = 16 * 1024;

interface SampledProblem {
  updated_at: string;
  samples: { id: number; input_size: number; output_size: number }[];
}

/**
 * What the page shows of `problem`'s samples. Each sample is its own read, so
 * one that fails leaves only itself as a download, and each is read again
 * once the problem changed, its last text staying on screen until then.
 */
export function useSampleContents(
  problem: SampledProblem | undefined,
  problemId: number,
  contestId: number | undefined,
  viewerKey: string,
  enabled: boolean,
): SampleContentMap {
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const shown = (problem?.samples ?? []).filter(
    (sample) =>
      Math.min(sample.input_size, sample.output_size) <= INLINE_SAMPLE_MAX_SIZE,
  );
  const results = useQueries({
    queries: shown.map((sample) => {
      const sampleKey = [
        'problem-sample-contents',
        problemId,
        contestId ?? null,
        viewerKey,
        sample.id,
      ] as const;
      return {
        queryKey: [...sampleKey, problem?.updated_at] as const,
        enabled,
        placeholderData: () =>
          queryClient
            .getQueriesData<SampleContent>({ queryKey: sampleKey })
            .flatMap(([, content]) => content ?? [])
            .at(-1),
        queryFn: async ({
          signal,
        }: {
          signal: AbortSignal;
        }): Promise<SampleContent> => {
          const data = await fetchSampleCase(
            apiClient,
            problemId,
            contestId,
            sample.id,
            signal,
          );
          return {
            input:
              sample.input_size <= INLINE_SAMPLE_MAX_SIZE
                ? data.input
                : undefined,
            output:
              sample.output_size <= INLINE_SAMPLE_MAX_SIZE
                ? data.expected_output
                : undefined,
          };
        },
      };
    }),
  });
  const contents: SampleContentMap = {};
  results.forEach(({ data }, i) => {
    // One left out is offered as a download instead.
    if (data !== undefined) contents[shown[i].id] = data;
  });
  return contents;
}
