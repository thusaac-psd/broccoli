import { use, useMemo } from 'react';

import { ApiClientContext } from '@/api/api-client-context';
import { createPluginApi, type PluginApi } from '@/api/plugin-api';
import { createPluginRoutes, type PluginRoutes } from '@/api/plugin-routes';
import { settleIdempotent } from '@/hooks/idempotency';
import { useIdempotentRequest } from '@/hooks/use-idempotent-request';

/**
 * The HTTP API of the plugin `pluginId`, authenticated as the current user.
 * Paths are the plugin's own routes, e.g.
 * `usePluginApi('my-plugin').get('/api/plugins/my-plugin/contests/1/info')`.
 */
export function usePluginApi(pluginId: string): PluginApi {
  const context = use(ApiClientContext);
  if (!context) {
    throw new Error('usePluginApi must be used within an ApiClientProvider');
  }
  const sendIdempotent = useIdempotentRequest();
  const { apiFetch, baseUrl } = context;
  return useMemo(
    () =>
      createPluginApi({
        fetch: apiFetch,
        baseUrl,
        pluginId,
        sendSettled: (operation, request) =>
          settleIdempotent(sendIdempotent(operation, request)),
      }),
    [apiFetch, baseUrl, pluginId, sendIdempotent],
  );
}

/**
 * The routes of the plugin `pluginId`, typed by the `Routes` its contract
 * file declares: paths, bodies and answers are the ones its Rust handlers
 * compile with. The plugin's own tests write the file (`testing::Contract` of
 * the server SDK).
 */
export function usePluginRoutes<Routes>(
  pluginId: string,
): PluginRoutes<Routes> {
  const api = usePluginApi(pluginId);
  return useMemo(() => createPluginRoutes<Routes>(api), [api]);
}
