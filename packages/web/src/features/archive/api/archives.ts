import type { ApiClient, ApiSchemas } from '@broccoli/web-sdk/api';
import type { ServerTableParams } from '@broccoli/web-sdk/hooks';

export type Archive = ApiSchemas['ArchiveResponse'];

export const ARCHIVES_QUERY_KEY = ['admin-archives'] as const;

export type ArchiveStatus = Archive['status'];

export const ARCHIVE_STATUSES: readonly ArchiveStatus[] = [
  'queued',
  'running',
  'done',
  'failed',
];

export async function fetchArchives(
  apiClient: ApiClient,
  params: ServerTableParams & { status?: ArchiveStatus },
) {
  const { data, error } = await apiClient.GET('/archives', {
    params: {
      query: {
        page: params.page,
        per_page: params.per_page,
        status: params.status,
      },
    },
  });
  if (error) throw error;
  return { data: data.data, pagination: data.pagination };
}

/**
 * Start the download of a finished archive. The server hands out a
 * short-lived ticket, and the browser fetches the file with it, so a large
 * archive streams to disk instead of through memory.
 */
export async function downloadArchive(
  apiClient: ApiClient,
  apiBasePath: string,
  id: number,
) {
  const { data, error } = await apiClient.POST('/archives/{id}/download', {
    params: { path: { id } },
  });
  if (error) throw error;
  // A hidden frame, so a refused download (the archive deleted meanwhile)
  // never replaces the page; the file's attachment header saves it.
  const frame = document.createElement('iframe');
  frame.hidden = true;
  frame.src = `${apiBasePath}/archives/${id}/file?ticket=${encodeURIComponent(data.ticket)}`;
  document.body.appendChild(frame);
  // The download outlives the frame once it has started.
  setTimeout(() => frame.remove(), 60_000);
}
