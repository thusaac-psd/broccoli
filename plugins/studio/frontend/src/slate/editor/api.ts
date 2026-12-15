import {
  toRequestError,
  useApiBasePath,
  useApiClient,
  useApiFetch,
  usePluginApi,
} from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type { Kit, StoredKit } from '../kit.ts';
import type { Slate, SlateSummary, StoredSlate } from '../model.ts';

/** One of the contest's broadcast pictures, as the host lists it. */
export interface Asset {
  hash: string;
  name: string;
  width: number;
  height: number;
}

/** The slate routes, and the contest's broadcast pictures, for staff. */
export function useSlatesApi(contestId: number) {
  const api = usePluginApi('studio');
  const client = useApiClient();
  const apiFetch = useApiFetch();
  const base = useApiBasePath();
  return useMemo(() => {
    const slates = `/api/plugins/studio/contests/${contestId}/slates`;
    const kit = `/api/plugins/studio/contests/${contestId}/kit`;
    const send = async <T>(
      method: 'POST' | 'PUT' | 'DELETE',
      path: string,
      body?: unknown,
    ): Promise<T> => {
      const response = await api.fetch(path, {
        method,
        headers: { 'Content-Type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      if (!response.ok) throw await toRequestError(response);
      return (await response.json()) as T;
    };
    return {
      list: () => api.get<{ slates: SlateSummary[]; max: number }>(slates),
      /** A slate at its latest version. */
      read: (id: number) => api.get<StoredSlate>(`${slates}/${id}`),
      create: (name: string, slate?: Slate) =>
        send<StoredSlate>('POST', slates, { name, slate }),
      /** Saves over the version read; refused with `SLATE_CHANGED` when
          someone saved since. */
      save: (id: number, version: number, name: string, slate: Slate) =>
        send<StoredSlate>('PUT', `${slates}/${id}`, { version, name, slate }),
      remove: (id: number) => send<null>('DELETE', `${slates}/${id}`),
      kit: () => api.get<StoredKit>(kit),
      /** Saves over the version read; refused with `KIT_CHANGED` when
          someone saved since. */
      saveKit: (version: number, next: Kit) =>
        send<StoredKit>('PUT', kit, { version, kit: next }),
      assets: async (): Promise<Asset[]> => {
        const { data, error } = await client.GET(
          '/contests/{id}/broadcast-assets',
          { params: { path: { id: contestId } } },
        );
        if (error) throw error;
        return data.assets;
      },
      removeAsset: async (hash: string): Promise<void> => {
        const { error } = await client.DELETE(
          '/contests/{id}/broadcast-assets/{hash}',
          { params: { path: { id: contestId, hash } } },
        );
        if (error) throw error;
      },
      upload: async (file: File): Promise<Asset> => {
        const form = new FormData();
        form.append('file', file);
        const response = await apiFetch(
          `${base}/contests/${contestId}/broadcast-assets`,
          { method: 'POST', body: form },
        );
        if (!response.ok) throw await toRequestError(response);
        return (await response.json()) as Asset;
      },
    };
  }, [api, apiFetch, base, client, contestId]);
}
