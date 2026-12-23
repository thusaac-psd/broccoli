import {
  toRequestError,
  useApiBasePath,
  useApiClient,
  useApiFetch,
  usePluginRoutes,
} from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type { Routes } from '../../contract.gen.ts';
import type { Kit } from '../kit.ts';
import { type Slate, storedSlate } from '../model.ts';

const CONTEST = '/api/plugins/studio/contests/{contest_id}';

/** One of the contest's broadcast pictures, as the host lists it. */
export interface Asset {
  hash: string;
  name: string;
  width: number;
  height: number;
}

/** The slate routes, and the contest's broadcast pictures, for staff. */
export function useSlatesApi(contestId: number) {
  const routes = usePluginRoutes<Routes>('studio');
  const client = useApiClient();
  const apiFetch = useApiFetch();
  const base = useApiBasePath();
  return useMemo(() => {
    const path = { contest_id: contestId };
    const slate = (id: number) => ({ ...path, slate_id: id });
    return {
      list: () => routes.get(`${CONTEST}/slates`, { path }),
      /** A slate at its latest version. */
      read: async (id: number) =>
        storedSlate(
          await routes.get(`${CONTEST}/slates/{slate_id}`, { path: slate(id) }),
        ),
      create: async (name: string, content?: Slate) =>
        storedSlate(
          await routes.send('POST', `${CONTEST}/slates`, {
            path,
            body: { name, slate: content },
          }),
        ),
      /** Saves over the version read; refused with `SLATE_CHANGED` when
          someone saved since. */
      save: async (id: number, version: number, name: string, content: Slate) =>
        storedSlate(
          await routes.send('PUT', `${CONTEST}/slates/{slate_id}`, {
            path: slate(id),
            body: { version, name, slate: content },
          }),
        ),
      remove: (id: number) =>
        routes.send('DELETE', `${CONTEST}/slates/{slate_id}`, {
          path: slate(id),
        }),
      kit: () => routes.get(`${CONTEST}/kit`, { path }),
      /** Saves over the version read; refused with `KIT_CHANGED` when
          someone saved since. */
      saveKit: (version: number, next: Kit) =>
        routes.send('PUT', `${CONTEST}/kit`, {
          path,
          body: { version, kit: next },
        }),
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
  }, [routes, apiFetch, base, client, contestId]);
}
