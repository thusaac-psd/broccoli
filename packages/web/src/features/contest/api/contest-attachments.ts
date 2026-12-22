import type { ApiClient } from '@broccoli/web-sdk/api';

import type { Attachment } from '@/features/problem/api/attachments';

export const contestAttachmentsQueryKey = (contestId: number) =>
  ['contest-attachments', contestId] as const;

export async function fetchContestAttachments(
  apiClient: ApiClient,
  contestId: number,
): Promise<Attachment[]> {
  const { data, error } = await apiClient.GET('/contests/{id}/attachments', {
    params: { path: { id: contestId } },
  });
  if (error) throw error;

  return (data.attachments ?? []).map((att) => ({
    ...att,
    content_type: att.content_type ?? null,
  }));
}

export async function uploadContestAttachment(
  apiClient: ApiClient,
  contestId: number,
  file: File,
): Promise<Attachment> {
  const formData = new FormData();
  formData.append('file', file);

  const { data, error } = await apiClient.POST('/contests/{id}/attachments', {
    params: { path: { id: contestId } },
    body: formData,
    bodySerializer: (body) => body as BodyInit,
  });
  if (error) throw error;

  return { ...data, content_type: data.content_type ?? null };
}

export async function deleteContestAttachment(
  apiClient: ApiClient,
  contestId: number,
  refId: string,
): Promise<void> {
  const { error } = await apiClient.DELETE(
    '/contests/{id}/attachments/{ref_id}',
    { params: { path: { id: contestId, ref_id: refId } } },
  );
  if (error) throw error;
}

/** The attachment's bytes, read with the viewer's credentials. */
export async function downloadContestAttachment(
  apiClient: ApiClient,
  contestId: number,
  refId: string,
): Promise<Blob> {
  const { data, error } = await apiClient.GET(
    '/contests/{id}/attachments/{ref_id}',
    {
      params: { path: { id: contestId, ref_id: refId } },
      parseAs: 'blob',
    },
  );
  if (error) throw error;
  return data as Blob;
}
