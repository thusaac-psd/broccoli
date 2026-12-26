import { usePluginRoutes } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type { Routes } from '../contract.gen';
import type { AdminJobsQuery, ArbitraryJobInput, PrinterRef } from '../types';

const CONTEST = '/api/plugins/print/contests/{contest_id}';
const ADMIN = '/api/plugins/print/admin';

export function usePrintApi() {
  const routes = usePluginRoutes<Routes>('print');

  return useMemo(
    () => ({
      // Contestant
      printSubmission: (contest_id: number, submission_id: number) =>
        routes.post(`${CONTEST}/submissions/{submission_id}`, {
          path: { contest_id, submission_id },
        }),

      printArbitrary: ({ contest_id, ...body }: ArbitraryJobInput) =>
        routes.post(`${CONTEST}/jobs`, { path: { contest_id }, body }),

      contestSettings: (contest_id: number) =>
        routes.get(`${CONTEST}/settings`, { path: { contest_id } }),

      myJobs: (contest_id?: number) =>
        routes.get('/api/plugins/print/jobs/mine', { query: { contest_id } }),

      // Staff
      adminListJobs: (query: AdminJobsQuery) =>
        routes.get(`${ADMIN}/jobs`, { query: { ...query } }),

      approveJob: (id: number) =>
        routes.post(`${ADMIN}/jobs/{id}/approve`, { path: { id } }),
      reprintJob: (id: number) =>
        routes.post(`${ADMIN}/jobs/{id}/reprint`, { path: { id } }),
      cancelJob: (id: number) =>
        routes.post(`${ADMIN}/jobs/{id}/cancel`, { path: { id } }),

      contestSummary: (contest_id: number) =>
        routes.get(`${CONTEST}/summary`, { path: { contest_id } }),

      listStations: (contest_id: number) =>
        routes.get(`${ADMIN}/stations`, { query: { contest_id } }),

      getJob: (id: number) =>
        routes.get(`${ADMIN}/jobs/{id}`, { path: { id } }),

      /** Sends a job to one printer, or with none to any. */
      pinJob: (id: number, target: PrinterRef | null) =>
        routes.post(`${ADMIN}/jobs/{id}/pin`, {
          path: { id },
          body: { target },
        }),
    }),
    [routes],
  );
}
