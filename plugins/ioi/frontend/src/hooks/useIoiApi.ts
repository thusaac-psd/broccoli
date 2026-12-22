import { usePluginRoutes } from '@broccoli/web-sdk/api';
import type { ScoreboardPageQuery } from '@broccoli/web-sdk/contest';
import { useMemo } from 'react';

import type { Routes } from '../contract.gen';

const CONTEST = '/api/plugins/ioi/contests/{contest_id}';

export function useIoiApi() {
  const routes = usePluginRoutes<Routes>('ioi');

  return useMemo(
    () => ({
      getContestInfo: (contestId: number) =>
        routes.get(`${CONTEST}/info`, { path: { contest_id: contestId } }),

      /** The page of the scoreboard `query` asks for (`useScoreboardPaging`). */
      getScoreboard: (contestId: number, query: ScoreboardPageQuery) =>
        routes.get(`${CONTEST}/scoreboard`, {
          path: { contest_id: contestId },
          query,
        }),

      getTaskConfig: (contestId: number, problemId: number) =>
        routes.get(`${CONTEST}/problems/{problem_id}/config`, {
          path: { contest_id: contestId, problem_id: problemId },
        }),

      getTokenStatus: (contestId: number) =>
        routes.get(`${CONTEST}/token-status`, {
          path: { contest_id: contestId },
        }),

      useToken: (contestId: number, submissionId: number) =>
        routes.post(`${CONTEST}/submissions/{submission_id}/token`, {
          path: { contest_id: contestId, submission_id: submissionId },
        }),

      getSubmissionSubtaskScores: (contestId: number, submissionId: number) =>
        routes.get(`${CONTEST}/submissions/{submission_id}/subtask-scores`, {
          path: { contest_id: contestId, submission_id: submissionId },
        }),

      getSubmissionStatus: (contestId: number, problemId: number) =>
        routes.get(`${CONTEST}/problems/{problem_id}/submission-status`, {
          path: { contest_id: contestId, problem_id: problemId },
        }),
    }),
    [routes],
  );
}
