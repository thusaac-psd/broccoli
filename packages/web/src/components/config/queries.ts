import type { ApiClient, ApiSchemas } from '@broccoli/web-sdk/api';
import { useQuery } from '@tanstack/react-query';

import type { ConfigScope } from './types';

/** A config entry returned by resource-scoped config list endpoints. */
export type ConfigEntry = ApiSchemas['PluginConfigResponse'];
/** What a namespace reads and inherits at a resource scope. */
export type CascadeEntry = ApiSchemas['ConfigCascadeResponse'];

/** Every cascade query starts with this, so a save refreshes them all. */
export const CONFIG_CASCADE_QUERY_KEY = ['config-cascade'] as const;

export function configListQueryKey(scope: ConfigScope): string[] {
  switch (scope.scope) {
    case 'problem':
      return ['config-list', 'problem', String(scope.problemId)];
    case 'contest':
      return ['config-list', 'contest', String(scope.contestId)];
    case 'contest_problem':
      return [
        'config-list',
        'contest_problem',
        String(scope.contestId),
        String(scope.problemId),
      ];
    case 'plugin':
      return ['config-list', 'plugin', scope.pluginId];
  }
}

export function cascadeQueryKey(scope: ConfigScope) {
  return [...CONFIG_CASCADE_QUERY_KEY, scope] as const;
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
