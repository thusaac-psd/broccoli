import type { ApiClient, ApiSchemas } from '@broccoli/web-sdk/api';
import type { ChangedIds } from '@broccoli/web-sdk/live';
import { useQuery } from '@tanstack/react-query';

import type { ConfigScope } from './types';

/** A config entry returned by resource-scoped config list endpoints. */
export type ConfigEntry = ApiSchemas['PluginConfigResponse'];
/** What a namespace reads and inherits at a resource scope. */
export type CascadeEntry = ApiSchemas['ConfigCascadeResponse'];

/** The records a config at `scope` belongs to, as a change names them. */
export function configIds(scope: ConfigScope | undefined): ChangedIds {
  switch (scope?.scope) {
    case 'problem':
      return { problem: scope.problemId };
    case 'contest':
      return { contest: scope.contestId };
    case 'contest_problem':
      return { contest: scope.contestId, problem: scope.problemId };
    case 'plugin':
    case undefined:
      return {};
  }
}

export function configListQueryKey(scope: ConfigScope) {
  switch (scope.scope) {
    case 'problem':
      return ['config-list', 'problem', String(scope.problemId)] as const;
    case 'contest':
      return ['config-list', 'contest', String(scope.contestId)] as const;
    case 'contest_problem':
      return [
        'config-list',
        'contest_problem',
        String(scope.contestId),
        String(scope.problemId),
      ] as const;
    case 'plugin':
      return ['config-list', 'plugin', scope.pluginId] as const;
  }
}

export function cascadeQueryKey(scope: ConfigScope) {
  return ['config-cascade', scope] as const;
}

/**
 * The configs at a problem, contest or contest problem, each with its
 * namespace's schema from the self-describing endpoint. The plugin scope
 * lists its configs through the plugin's own route, so it lists none here.
 */
export async function fetchConfigList(
  apiClient: ApiClient,
  scope: ConfigScope,
): Promise<ConfigEntry[]> {
  const result = await (() => {
    switch (scope.scope) {
      case 'problem':
        return apiClient.GET('/problems/{id}/config', {
          params: { path: { id: scope.problemId } },
        });
      case 'contest':
        return apiClient.GET('/contests/{id}/config', {
          params: { path: { id: scope.contestId } },
        });
      case 'contest_problem':
        return apiClient.GET('/contests/{id}/problems/{problem_id}/config', {
          params: {
            path: { id: scope.contestId, problem_id: scope.problemId },
          },
        });
      case 'plugin':
        return Promise.resolve({ data: [], error: undefined });
    }
  })();
  if (result.error) throw result.error;
  return result.data ?? [];
}

/**
 * What each namespace reads and inherits at a resource scope, as the server
 * resolves it with the cascade rule plugins read configs by.
 */
export async function fetchCascade(
  apiClient: ApiClient,
  scope: ConfigScope,
): Promise<CascadeEntry[]> {
  const result = await (() => {
    switch (scope.scope) {
      case 'problem':
        return apiClient.GET('/problems/{id}/config/cascade', {
          params: { path: { id: scope.problemId } },
        });
      case 'contest':
        return apiClient.GET('/contests/{id}/config/cascade', {
          params: { path: { id: scope.contestId } },
        });
      case 'contest_problem':
        return apiClient.GET(
          '/contests/{id}/problems/{problem_id}/config/cascade',
          {
            params: {
              path: { id: scope.contestId, problem_id: scope.problemId },
            },
          },
        );
      case 'plugin':
        return Promise.resolve({ data: [], error: undefined });
    }
  })();
  if (result.error) throw result.error;
  return result.data ?? [];
}

export function useConfigList(
  apiClient: ApiClient,
  scope: ConfigScope,
  enabled = true,
) {
  return useQuery({
    queryKey: configListQueryKey(scope),
    queryFn: () => fetchConfigList(apiClient, scope),
    enabled: enabled && scope.scope !== 'plugin',
  });
}

export function useConfigCascade(
  apiClient: ApiClient,
  scope: ConfigScope,
  enabled = true,
) {
  return useQuery({
    queryKey: cascadeQueryKey(scope),
    queryFn: () => fetchCascade(apiClient, scope),
    enabled: enabled && scope.scope !== 'plugin',
  });
}

export function enablementQueryKey(scope: ConfigScope, pluginId: string) {
  return ['plugin-enablement', scope, pluginId] as const;
}

/**
 * Whether `pluginId` runs at `scope` by the scope's own record: `null` when
 * it has none and follows the scope above.
 */
export async function fetchEnablement(
  apiClient: ApiClient,
  scope: ConfigScope,
  pluginId: string,
): Promise<boolean | null> {
  const result = await (() => {
    switch (scope.scope) {
      case 'plugin':
        return apiClient.GET('/admin/plugins/{id}/enablement', {
          params: { path: { id: scope.pluginId } },
        });
      case 'problem':
        return apiClient.GET('/problems/{id}/enablement/{plugin_id}', {
          params: { path: { id: scope.problemId, plugin_id: pluginId } },
        });
      case 'contest':
        return apiClient.GET('/contests/{id}/enablement/{plugin_id}', {
          params: { path: { id: scope.contestId, plugin_id: pluginId } },
        });
      case 'contest_problem':
        return apiClient.GET(
          '/contests/{id}/problems/{problem_id}/enablement/{plugin_id}',
          {
            params: {
              path: {
                id: scope.contestId,
                problem_id: scope.problemId,
                plugin_id: pluginId,
              },
            },
          },
        );
    }
  })();
  if (result.error) throw result.error;
  return result.data.enabled ?? null;
}

/** Records whether `pluginId` runs at `scope`; `null` removes the record. */
export async function putEnablement(
  apiClient: ApiClient,
  scope: ConfigScope,
  pluginId: string,
  enabled: boolean | null,
): Promise<void> {
  const body = { enabled };
  const result = await (() => {
    switch (scope.scope) {
      case 'plugin':
        return apiClient.PUT('/admin/plugins/{id}/enablement', {
          params: { path: { id: scope.pluginId } },
          body,
        });
      case 'problem':
        return apiClient.PUT('/problems/{id}/enablement/{plugin_id}', {
          params: { path: { id: scope.problemId, plugin_id: pluginId } },
          body,
        });
      case 'contest':
        return apiClient.PUT('/contests/{id}/enablement/{plugin_id}', {
          params: { path: { id: scope.contestId, plugin_id: pluginId } },
          body,
        });
      case 'contest_problem':
        return apiClient.PUT(
          '/contests/{id}/problems/{problem_id}/enablement/{plugin_id}',
          {
            params: {
              path: {
                id: scope.contestId,
                problem_id: scope.problemId,
                plugin_id: pluginId,
              },
            },
            body,
          },
        );
    }
  })();
  if (result.error) throw result.error;
}
