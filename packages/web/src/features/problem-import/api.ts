import {
  type ApiClient,
  type ApiSchemas,
  useApiClient,
} from '@broccoli/web-sdk/api';
import { useQuery } from '@tanstack/react-query';

import { awaitImportJob } from '@/lib/import-job';

export type PackagePreview = ApiSchemas['PackagePreview'];
export type PackageNote = ApiSchemas['PackageNoteView'];
export type PackageFormatRef = ApiSchemas['PackageFormatRef'];

/** A format's `plugin/id` name, as the API takes it. */
export function formatName(format: PackageFormatRef): string {
  return `${format.plugin_id}/${format.id}`;
}

/** The package formats this server reads. */
export function usePackageFormats({
  enabled = true,
}: { enabled?: boolean } = {}) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: ['problem-package-formats'],
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/problem-packages/formats');
      if (error) throw error;
      return data.formats;
    },
    enabled,
    staleTime: 60_000,
  });
}

/** Answers a preview job's preview, or throws what it failed with. */
async function previewOf(
  apiClient: ApiClient,
  started: Parameters<typeof awaitImportJob>[1],
): Promise<PackagePreview> {
  const { data, error } = await awaitImportJob(
    apiClient,
    started,
    'package_preview',
  );
  if (!data) throw error;
  return data.preview;
}

/** Uploads `file` and answers its preview. */
export async function stagePackage(
  apiClient: ApiClient,
  file: File,
): Promise<PackagePreview> {
  const started = await apiClient.POST('/problem-packages', {
    // The schema types the multipart body; the form below is what is sent.
    body: { file },
    bodySerializer: () => {
      const form = new FormData();
      form.append('file', file);
      return form;
    },
  });
  return previewOf(apiClient, started);
}

/** The preview of a staged package read as `format`. */
export async function previewPackage(
  apiClient: ApiClient,
  pkg: string,
  format: string,
): Promise<PackagePreview> {
  const started = await apiClient.POST('/problem-packages/{package}/preview', {
    params: { path: { package: pkg } },
    body: { format },
  });
  return previewOf(apiClient, started);
}
