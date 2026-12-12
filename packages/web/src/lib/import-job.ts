import type { ApiClient, ApiSchemas } from '@broccoli/web-sdk/api';

export type ImportJob = ApiSchemas['ImportJobResponse'];
export type ImportResult = ApiSchemas['ImportResult'];
export type ImportProgress = ApiSchemas['ImportJobProgress'];

/** The first wait between looks at a running job, in milliseconds. */
const FIRST_WAIT_MS = 300;
/** The longest wait between looks at a running job, in milliseconds. */
const LONGEST_WAIT_MS = 3000;

/**
 * Waits for the import `started` (a request's answer that queued a job) to
 * end, looking at the job less often the longer it runs, and answers like
 * the request would have had it imported while it waited: `{ data }` with
 * the job's result of kind `kind`, or `{ error }` with the error body it
 * failed with (the same codes and details the request answers, such as
 * `CONFIG_WOULD_BREAK`). An answer that started no job is answered as it is.
 * `onProgress` hears each running job's progress.
 */
export async function awaitImportJob<K extends ImportResult['kind']>(
  apiClient: ApiClient,
  started: { data?: ImportJob; error?: unknown },
  kind: K,
  onProgress?: (progress: ImportProgress) => void,
): Promise<{ data?: Extract<ImportResult, { kind: K }>; error?: unknown }> {
  if (!started.data) return { error: started.error };
  let job = started.data;
  let wait = FIRST_WAIT_MS;
  while (job.status === 'queued' || job.status === 'running') {
    onProgress?.(job.progress);
    await new Promise((resume) => setTimeout(resume, wait));
    wait = Math.min(wait * 2, LONGEST_WAIT_MS);
    const { data, error } = await apiClient.GET('/import-jobs/{id}', {
      params: { path: { id: job.id } },
    });
    if (error) return { error };
    job = data;
  }
  if (job.status === 'failed') return { error: job.error?.error };
  const result = job.result;
  if (!result || result.kind !== kind) {
    throw new Error(`import job ${job.id} ended without a ${kind} result`);
  }
  return { data: result as Extract<ImportResult, { kind: K }> };
}
