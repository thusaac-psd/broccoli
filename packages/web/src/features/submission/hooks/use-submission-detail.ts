import { useApiClient } from '@broccoli/web-sdk/api';
import {
  contestChannel,
  SITE_CHANNEL,
  useLiveQuery,
} from '@broccoli/web-sdk/live';
import {
  JUDGING_POLL_MS,
  type Submission,
  submissionPollPace,
  submissionViewKeys,
} from '@broccoli/web-sdk/submission';
import { useQueryClient } from '@tanstack/react-query';

export function useSubmissionDetail(submissionId: number) {
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  // Where its changes are heard follows the submission, once loaded (this
  // hook renders again whenever it loads or changes).
  const loaded = queryClient.getQueryData<Submission>(
    submissionViewKeys.detail(submissionId),
  );
  const channel =
    loaded === undefined
      ? null
      : loaded.contest_id == null
        ? SITE_CHANNEL
        : contestChannel(loaded.contest_id);

  return useLiveQuery<Submission>({
    queryKey: submissionViewKeys.detail(submissionId),
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/submissions/{id}', {
        params: { path: { id: submissionId } },
      });
      if (error) throw error;
      return data;
    },
    // Polls at the submission's pace (`submissionPollPace`) until nothing
    // more can change for this viewer, slower while polls fail; a hidden or
    // gone submission (403, 404) stops it. Its progress moves with judging,
    // which no event tells, so live keeps the pace.
    pace: (submission) =>
      submission ? submissionPollPace(submission) : JUDGING_POLL_MS,
    // Its author hears when its result is in, in its contest or on the site,
    // and reads it then: sooner than the poll for one a plugin outage holds.
    live: {
      channel,
      topics: 'submission',
      subject: (subject) => subject === submissionId,
      spreadMs: 0,
      livePace: null,
    },
  });
}
