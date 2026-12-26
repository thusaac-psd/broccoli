import {
  type ApiClient,
  type ApiSchemas,
  errorKind,
  retryAfterOf,
  retryCanFix,
} from '@broccoli/web-sdk/api';

export type ImportJob = ApiSchemas['ImportJobResponse'];
export type ImportResult = ApiSchemas['ImportResult'];
export type ImportProgress = ApiSchemas['ImportJobProgress'];

/** The first wait between looks at a running job, in milliseconds. */
const FIRST_WAIT_MS = 300;
/** The longest wait between looks at a running job, in milliseconds. */
const LONGEST_WAIT_MS = 3000;
/**
 * How many looks in a row may fail before the job is given up on: about a
 * minute at the longest wait, enough for a server restart or a network that
 * drops for a moment.
 */
export const FAILED_LOOKS_MAX = 20;

/** How an import ended, as its request would have answered. */
export interface ImportOutcome<T> {
  data?: T;
  error?: unknown;
  /**
   * The job started and could no longer be looked at (`error` says why): it
   * may still run, or have ended either way. Nothing failed that is known
   * of, and starting it again could import twice.
   */
  lost?: boolean;
}

/**
 * Waits for the import `started` (a request's answer that queued a job) to
 * end, looking at the job less often the longer it runs, and answers like
 * the request would have had it imported while it waited: `{ data }` with
 * the job's result of kind `kind`, or `{ error }` with the error body it
 * failed with (the same codes and details the request answers, such as
 * `CONFIG_WOULD_BREAK`). An answer that started no job is answered as it is.
 * A look that gets no answer, or a server failure, says nothing about the
 * job, so it is looked at again, up to `FAILED_LOOKS_MAX` times in a row,
 * and then answered as `lost`. `onProgress` hears each running job's
 * progress.
 */
export async function awaitImportJob<K extends ImportResult['kind']>(
  apiClient: Pick<ApiClient, 'GET'>,
  started: { data?: ImportJob; error?: unknown },
  kind: K,
  {
    onProgress,
    sleep = (ms) => new Promise((resume) => setTimeout(resume, ms)),
  }: {
    onProgress?: (progress: ImportProgress) => void;
    sleep?: (ms: number) => Promise<void>;
  } = {},
): Promise<ImportOutcome<Extract<ImportResult, { kind: K }>>> {
  if (!started.data) return { error: started.error };
  let job = started.data;
  let wait = FIRST_WAIT_MS;
  let failedLooks = 0;
  while (job.status === 'queued' || job.status === 'running') {
    onProgress?.(job.progress);
    await sleep(wait);
    wait = Math.min(wait * 2, LONGEST_WAIT_MS);
    const { data, error } = await apiClient
      .GET('/import-jobs/{id}', { params: { path: { id: job.id } } })
      .catch((error: unknown) => ({ data: undefined, error }));
    if (data) {
      job = data;
      failedLooks = 0;
      continue;
    }
    failedLooks += 1;
    if (!retryCanFix(errorKind(error)) || failedLooks >= FAILED_LOOKS_MAX) {
      return { error, lost: true };
    }
    wait = Math.max(wait, retryAfterOf(error) ?? 0);
  }
  if (job.status === 'failed') return { error: job.error?.error };
  const result = job.result;
  if (!result || result.kind !== kind) {
    throw new Error(`import job ${job.id} ended without a ${kind} result`);
  }
  return { data: result as Extract<ImportResult, { kind: K }> };
}
