import {
  type ApiClient,
  type ApiSchemas,
  useApiClient,
} from '@broccoli/web-sdk/api';
import { useQuery } from '@tanstack/react-query';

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

/** Uploads `file` and answers its preview. */
export async function stagePackage(
  apiClient: ApiClient,
  file: File,
): Promise<PackagePreview> {
  const { data, error } = await apiClient.POST('/problem-packages', {
    // The schema types the multipart body; the form below is what is sent.
    body: { file },
    bodySerializer: () => {
      const form = new FormData();
      form.append('file', file);
      return form;
    },
  });
  if (error) throw error;
  return data;
}

/** The preview of a staged package read as `format`. */
export async function previewPackage(
  apiClient: ApiClient,
  pkg: string,
  format: string,
): Promise<PackagePreview> {
  const { data, error } = await apiClient.GET('/problem-packages/{package}', {
    params: { path: { package: pkg }, query: { format } },
  });
  if (error) throw error;
  return data;
}
