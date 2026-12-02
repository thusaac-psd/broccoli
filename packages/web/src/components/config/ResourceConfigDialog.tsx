import {
  type ApiSchemas,
  errorCodeKey,
  parseApiError,
  useApiClient,
} from '@broccoli/web-sdk/api';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import {
  pluginKeys,
  pluginName,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import type { PluginDetail } from '@broccoli/web-sdk/plugin';
import {
  Label,
  QueryErrorState,
  QueryLoading,
  RefreshFailedNotice,
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { READINESS_QUERY_KEY } from '@/features/admin/hooks/use-readiness';

import { ConfigForm } from './ConfigForm';
import type { ConfigScope, InheritedConfig } from './types';

type ConfigSchemaResponse = PluginDetail['config_schemas'][number];

/**
 * A plugin's settings the dialog shows: its namespaces' schemas, or, when
 * this server does not serve the plugin, the code its routes answer
 * (`unavailable`), which the dialog says in place of the form.
 */
interface PluginSettings {
  pluginId: string;
  schemas: ConfigSchemaResponse[];
  unavailable?: string;
}
type PluginDetailResponse = PluginDetail;

/** A config entry returned by resource-scoped config list endpoints. */
type ConfigEntry = ApiSchemas['PluginConfigResponse'];

/** The enabled toggle's "inherit from the parent scope" option. */
const INHERIT = 'unset';

export interface ResourceConfigDialogProps {
  scope: ConfigScope;
  resourceLabel: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

// Stable empty fallbacks. Disabled queries would otherwise produce a fresh
// `[]` default on every render, cascading new identities through the memos
// below and re-firing every effect that depends on them.
const EMPTY_PLUGIN_DETAILS: PluginDetailResponse[] = [];
const EMPTY_CONFIG_ENTRIES: ConfigEntry[] = [];
const EMPTY_PLUGIN_SCHEMAS: PluginSettings[] = [];

function buildConfigCallbacks(
  apiClient: ReturnType<typeof useApiClient>,
  scope: ConfigScope,
  pluginId: string,
  namespace: string,
) {
  switch (scope.scope) {
    case 'plugin':
      return {
        getConfig: async () => {
          const { data, error } = await apiClient.GET(
            '/admin/plugins/{id}/config',
            {
              params: {
                path: { id: scope.pluginId },
              },
            },
          );
          if (error) throw error;
          const entry = data?.find(
            (item: ConfigEntry) => item.namespace === namespace,
          );
          return (entry?.config ?? {}) as Record<string, unknown>;
        },
        putConfig: async (config: Record<string, unknown>) => {
          const { data, error } = await apiClient.PUT(
            '/admin/plugins/{id}/config/{namespace}',
            {
              params: {
                path: { id: scope.pluginId, namespace },
              },
              body: { config },
            },
          );
          return { error, config: data?.config as Record<string, unknown> };
        },
        deleteConfig: async () => {
          const { error } = await apiClient.DELETE(
            '/admin/plugins/{id}/config/{namespace}',
            {
              params: {
                path: { id: scope.pluginId, namespace },
              },
            },
          );
          return { error };
        },
      };
    case 'contest':
      return {
        getConfig: async () => {
          const { data, error } = await apiClient.GET(
            '/contests/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.contestId, plugin_id: pluginId, namespace },
              },
            },
          );
          if (error) throw error;
          return (data?.config ?? {}) as Record<string, unknown>;
        },
        putConfig: async (
          config: Record<string, unknown>,
          enabled?: boolean | null,
        ) => {
          const { data, error } = await apiClient.PUT(
            '/contests/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.contestId, plugin_id: pluginId, namespace },
              },
              body: { config, ...(enabled !== undefined ? { enabled } : {}) },
            },
          );
          return { error, config: data?.config as Record<string, unknown> };
        },
        deleteConfig: async () => {
          const { error } = await apiClient.DELETE(
            '/contests/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.contestId, plugin_id: pluginId, namespace },
              },
            },
          );
          return { error };
        },
      };
    case 'problem':
      return {
        getConfig: async () => {
          const { data, error } = await apiClient.GET(
            '/problems/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.problemId, plugin_id: pluginId, namespace },
              },
            },
          );
          if (error) throw error;
          return (data?.config ?? {}) as Record<string, unknown>;
        },
        putConfig: async (
          config: Record<string, unknown>,
          enabled?: boolean | null,
        ) => {
          const { data, error } = await apiClient.PUT(
            '/problems/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.problemId, plugin_id: pluginId, namespace },
              },
              body: { config, ...(enabled !== undefined ? { enabled } : {}) },
            },
          );
          return { error, config: data?.config as Record<string, unknown> };
        },
        deleteConfig: async () => {
          const { error } = await apiClient.DELETE(
            '/problems/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.problemId, plugin_id: pluginId, namespace },
              },
            },
          );
          return { error };
        },
      };
    case 'contest_problem':
      return {
        getConfig: async () => {
          const { data, error } = await apiClient.GET(
            '/contests/{id}/problems/{problem_id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: {
                  id: scope.contestId,
                  problem_id: scope.problemId,
                  plugin_id: pluginId,
                  namespace,
                },
              },
            },
          );
          if (error) throw error;
          return (data?.config ?? {}) as Record<string, unknown>;
        },
        putConfig: async (config: Record<string, unknown>) => {
          const { data, error } = await apiClient.PUT(
            '/contests/{id}/problems/{problem_id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: {
                  id: scope.contestId,
                  problem_id: scope.problemId,
                  plugin_id: pluginId,
                  namespace,
                },
              },
              body: { config },
            },
          );
          return { error, config: data?.config as Record<string, unknown> };
        },
        deleteConfig: async () => {
          const { error } = await apiClient.DELETE(
            '/contests/{id}/problems/{problem_id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: {
                  id: scope.contestId,
                  problem_id: scope.problemId,
                  plugin_id: pluginId,
                  namespace,
                },
              },
            },
          );
          return { error };
        },
      };
  }
}

/** Fetch the config list for a resource-scoped config (problem/contest/contest_problem).
 *  Returns config entries with embedded json_schema from the self-describing endpoint. */
function useResourceConfigList(
  apiClient: ReturnType<typeof useApiClient>,
  scope: ConfigScope,
  open: boolean,
) {
  return useQuery<ConfigEntry[]>({
    queryKey: configListQueryKey(scope),
    queryFn: async () => {
      let result: { data?: unknown; error?: unknown };

      switch (scope.scope) {
        case 'problem':
          result = await apiClient.GET('/problems/{id}/config', {
            params: { path: { id: scope.problemId } },
          });
          break;
        case 'contest':
          result = await apiClient.GET('/contests/{id}/config', {
            params: { path: { id: scope.contestId } },
          });
          break;
        case 'contest_problem':
          result = await apiClient.GET(
            '/contests/{id}/problems/{problem_id}/config',
            {
              params: {
                path: {
                  id: scope.contestId,
                  problem_id: scope.problemId,
                },
              },
            },
          );
          break;
        case 'plugin':
          // Never fetched (`enabled` below): the plugin scope lists its
          // configs through the plugin's own route.
          return [];
      }

      if (result.error) throw result.error;
      return (result.data ?? []) as ConfigEntry[]; // All three endpoints return PluginConfigResponse[]
    },
    enabled: open && scope.scope !== 'plugin',
  });
}

/**
 * What each namespace reads and inherits at a resource scope, as the server
 * resolves it with the cascade rule plugins read configs by.
 */
async function fetchCascade(
  apiClient: ReturnType<typeof useApiClient>,
  scope: ConfigScope,
) {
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

function configListQueryKey(scope: ConfigScope): string[] {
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

/**
 * Convert config list entries into the pluginsWithSchemas structure the
 * dialog expects. A plugin this server does not serve keeps its tab, which
 * says why in place of its settings.
 */
function configEntriesToPluginSchemas(
  entries: ConfigEntry[],
): PluginSettings[] {
  const byPlugin = new Map<string, PluginSettings>();

  for (const entry of entries) {
    if (entry.unavailable) {
      byPlugin.set(entry.plugin_id, {
        pluginId: entry.plugin_id,
        schemas: [],
        unavailable: entry.unavailable,
      });
      continue;
    }
    if (!entry.json_schema) continue;

    if (!byPlugin.has(entry.plugin_id)) {
      byPlugin.set(entry.plugin_id, {
        pluginId: entry.plugin_id,
        schemas: [],
      });
    }

    byPlugin.get(entry.plugin_id)!.schemas.push({
      namespace: entry.namespace,
      description: entry.description ?? undefined,
      scopes: [], // Not needed since we already know the scope matches
      json_schema: entry.json_schema as Record<string, unknown>,
    });
  }

  return Array.from(byPlugin.values());
}

/** For plugin scope, use GET /admin/plugins (admin-only). */
function usePluginScopeSchemas(
  apiClient: ReturnType<typeof useApiClient>,
  scope: ConfigScope,
  open: boolean,
) {
  const query = useQuery({
    queryKey: ['admin-plugins'],
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/plugins');
      if (error) throw error;
      return data;
    },
    enabled: open && scope.scope === 'plugin',
  });
  const plugins = query.data ?? EMPTY_PLUGIN_DETAILS;

  // Depend on the primitive plugin id, not the scope object (callers pass
  // inline scope literals, so the object identity changes on every render).
  const scopePluginId = scope.scope === 'plugin' ? scope.pluginId : null;

  const schemas = useMemo(() => {
    if (scopePluginId === null) return EMPTY_PLUGIN_SCHEMAS;
    return plugins
      .filter((p: PluginDetailResponse) => p.id === scopePluginId)
      .map(
        (p: PluginDetailResponse): PluginSettings => ({
          pluginId: p.id,
          schemas: p.config_schemas.filter((s: ConfigSchemaResponse) =>
            s.scopes.includes('plugin'),
          ),
        }),
      )
      .filter((e: { schemas: ConfigSchemaResponse[] }) => e.schemas.length > 0);
  }, [plugins, scopePluginId]);
  return { schemas, query };
}

export function ResourceConfigDialog({
  scope,
  resourceLabel,
  open,
  onOpenChange,
}: ResourceConfigDialogProps) {
  const { t } = useTranslation();
  const pluginText = usePluginText();
  const apiClient = useApiClient();

  // For plugin scope, use admin endpoint
  const { schemas: pluginSchemas, query: pluginsQuery } = usePluginScopeSchemas(
    apiClient,
    scope,
    open,
  );

  // For resource scopes, use self-describing config list endpoint
  const configQuery = useResourceConfigList(apiClient, scope, open);
  const configEntries = configQuery.data ?? EMPTY_CONFIG_ENTRIES;

  const scopeKind = scope.scope;
  // The query the schema list comes from, so a failed or unfinished load is
  // never shown as "no settings".
  const source = useQueryState<unknown>(
    scopeKind === 'plugin' ? pluginsQuery : configQuery,
  );
  const pluginsWithSchemas = useMemo(() => {
    if (scopeKind === 'plugin') return pluginSchemas;
    return configEntriesToPluginSchemas(configEntries);
  }, [scopeKind, pluginSchemas, configEntries]);

  const [activePlugin, setActivePlugin] = useState('');
  const [activeNamespace, setActiveNamespace] = useState('');

  // Initialize/repair the selection without ever clobbering a valid one:
  // only fall back to the first plugin when the current selection is empty
  // or no longer present (e.g. the dialog was reused for another resource).
  useEffect(() => {
    if (!open || pluginsWithSchemas.length === 0) return;
    const current = pluginsWithSchemas.find((e) => e.pluginId === activePlugin);
    if (!current) {
      setActivePlugin(pluginsWithSchemas[0].pluginId);
      setActiveNamespace(pluginsWithSchemas[0].schemas[0]?.namespace ?? '');
      return;
    }
    if (!current.schemas.some((s) => s.namespace === activeNamespace)) {
      setActiveNamespace(current.schemas[0]?.namespace ?? '');
    }
  }, [open, pluginsWithSchemas, activePlugin, activeNamespace]);

  // A save changes what every narrower scope inherits.
  const invalidateKeys = [
    configListQueryKey(scope),
    ['config-cascade'],
    [...READINESS_QUERY_KEY],
  ];
  if (scope.scope === 'plugin') invalidateKeys.push(['admin-plugins']);
  if (scope.scope === 'contest' || scope.scope === 'contest_problem')
    invalidateKeys.push(['admin-contests']);
  if (scope.scope === 'problem' || scope.scope === 'contest_problem')
    invalidateKeys.push(['admin-problems']);

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="right"
        size="3xl"
        className="flex flex-col overflow-hidden p-0"
      >
        <SheetHeader className="shrink-0 border-b px-6 py-4">
          <SheetTitle>{t('config.title', { name: resourceLabel })}</SheetTitle>
          <SheetDescription>{t('config.description')}</SheetDescription>
        </SheetHeader>

        <div className="flex-1 overflow-y-auto px-6 py-5">
          {source.status === 'error' ? (
            <QueryErrorState state={source} failure={t('config.loadFailed')} />
          ) : source.status === 'loading' ? (
            <QueryLoading />
          ) : pluginsWithSchemas.length === 0 ? (
            <div className="py-12 text-center text-muted-foreground text-sm">
              {t('config.noSchemas')}
            </div>
          ) : pluginsWithSchemas.length === 1 ? (
            pluginsWithSchemas[0].unavailable ? (
              <UnavailableNotice settings={pluginsWithSchemas[0]} />
            ) : (
              <SinglePluginContent
                pluginId={pluginsWithSchemas[0].pluginId}
                schemas={pluginsWithSchemas[0].schemas}
                apiClient={apiClient}
                scope={scope}
                open={open}
                invalidateKeys={invalidateKeys}
              />
            )
          ) : (
            <Tabs
              value={activePlugin}
              onValueChange={(v) => {
                setActivePlugin(v);
                const entry = pluginsWithSchemas.find((e) => e.pluginId === v);
                if (entry)
                  setActiveNamespace(entry.schemas[0]?.namespace ?? '');
              }}
            >
              <TabsList>
                {pluginsWithSchemas.map((entry) => (
                  <TabsTrigger key={entry.pluginId} value={entry.pluginId}>
                    {pluginText(
                      pluginKeys.name(entry.pluginId),
                      entry.pluginId,
                    )}
                  </TabsTrigger>
                ))}
              </TabsList>
              {pluginsWithSchemas.map((entry) => (
                <TabsContent key={entry.pluginId} value={entry.pluginId}>
                  {entry.unavailable ? (
                    <UnavailableNotice settings={entry} />
                  ) : (
                    <SinglePluginContent
                      pluginId={entry.pluginId}
                      schemas={entry.schemas}
                      apiClient={apiClient}
                      scope={scope}
                      open={open && activePlugin === entry.pluginId}
                      invalidateKeys={invalidateKeys}
                      activeNamespace={activeNamespace}
                      onNamespaceChange={setActiveNamespace}
                    />
                  )}
                </TabsContent>
              ))}
            </Tabs>
          )}
        </div>
      </SheetContent>
    </Sheet>
  );
}

/**
 * Why this server shows none of a plugin's settings, in the words of the
 * code its config routes answer here, naming the plugin.
 */
function UnavailableNotice({ settings }: { settings: PluginSettings }) {
  const { t, lookup } = useTranslation();
  const plugin = pluginName(lookup, settings.pluginId);
  const text =
    (settings.unavailable &&
      lookup(errorCodeKey(settings.unavailable), { plugin })) ||
    t('config.loadFailed');
  return (
    <div
      role="status"
      className="rounded-lg border border-amber-500/30 bg-amber-500/10 px-4 py-3 text-sm text-amber-800 dark:text-amber-300"
    >
      {text}
    </div>
  );
}

function SinglePluginContent({
  pluginId,
  schemas,
  apiClient,
  scope,
  open,
  invalidateKeys,
  activeNamespace: controlledNamespace,
  onNamespaceChange,
}: {
  pluginId: string;
  schemas: ConfigSchemaResponse[];
  apiClient: ReturnType<typeof useApiClient>;
  scope: ConfigScope;
  open: boolean;
  invalidateKeys: string[][];
  activeNamespace?: string;
  onNamespaceChange?: (ns: string) => void;
}) {
  const { t } = useTranslation();
  const pluginText = usePluginText();
  const [localNamespace, setLocalNamespace] = useState(
    schemas[0]?.namespace ?? '',
  );
  const activeNs = controlledNamespace ?? localNamespace;
  const setActiveNs = onNamespaceChange ?? setLocalNamespace;

  const showEnabledToggle =
    scope.scope === 'contest' || scope.scope === 'problem';
  // 'unset' (no config row), true, or false.
  const [enabled, setEnabled] = useState<'unset' | boolean>('unset');
  const enabledRef = useRef<'unset' | boolean>('unset');
  enabledRef.current = enabled;

  useEffect(() => {
    if (!open || !showEnabledToggle || schemas.length === 0) return;
    let cancelled = false;

    const fetchRowEnabled = async (
      namespace: string,
    ): Promise<boolean | null> => {
      try {
        if (scope.scope === 'contest') {
          const { data } = await apiClient.GET(
            '/contests/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.contestId, plugin_id: pluginId, namespace },
              },
            },
          );
          return data?.enabled ?? null;
        }
        if (scope.scope === 'problem') {
          const { data } = await apiClient.GET(
            '/problems/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.problemId, plugin_id: pluginId, namespace },
              },
            },
          );
          return data?.enabled ?? null;
        }
        return null;
      } catch {
        return null;
      }
    };

    // Enablement is stored per (plugin, namespace) config row; the server
    // merges same-scope rows with true-wins semantics (hooks.rs). Load ALL
    // rows and apply the same merge so the toggle reflects what the server
    // will actually do: any true wins, else any false, else unset.
    Promise.all(schemas.map((s) => fetchRowEnabled(s.namespace))).then(
      (rows) => {
        if (cancelled) return;
        setEnabled(
          rows.includes(true) ? true : rows.includes(false) ? false : 'unset',
        );
      },
    );

    return () => {
      cancelled = true;
    };
  }, [open, showEnabledToggle, schemas, apiClient, scope, pluginId]);

  // Same guard as the plugin-level selection: never clobber a still-valid
  // namespace selection when the schema list refreshes (e.g. after a save
  // invalidates the config list query).
  useEffect(() => {
    if (open && schemas.length > 0 && !controlledNamespace) {
      setLocalNamespace((ns) =>
        schemas.some((s) => s.namespace === ns) ? ns : schemas[0].namespace,
      );
    }
  }, [open, schemas, controlledNamespace]);

  // What each namespace inherits at this scope, as the server resolves it.
  const cascadeQuery = useQuery({
    queryKey: ['config-cascade', scope],
    queryFn: () => fetchCascade(apiClient, scope),
    enabled: open && scope.scope !== 'plugin',
  });
  // A form shown without what it inherits would read the schema's defaults
  // as inherited, so it waits for the cascade and says when it failed.
  const cascade = useQueryState(cascadeQuery);
  const cascadeEntries = loadedData(cascade);
  const inheritedByNamespace = useMemo(() => {
    const byNamespace: Record<string, InheritedConfig> = {};
    for (const entry of cascadeEntries ?? []) {
      if (entry.plugin_id === pluginId) {
        byNamespace[entry.namespace] = entry.inherited;
      }
    }
    return byNamespace;
  }, [cascadeEntries, pluginId]);

  const rawCallbacks = useMemo(
    () =>
      Object.fromEntries(
        schemas.map((s) => [
          s.namespace,
          buildConfigCallbacks(apiClient, scope, pluginId, s.namespace),
        ]),
      ),
    [apiClient, scope, pluginId, schemas],
  );

  // The enabled toggle is form-local state - persisted via the form's Save
  // button, not auto-saved. This avoids a race condition where the toggle's
  // read-modify-write overlaps with a concurrent form save on slow networks.
  const handleEnabledChange = useCallback((newEnabled: 'unset' | boolean) => {
    setEnabled(newEnabled);
    enabledRef.current = newEnabled;
  }, []);

  // The UI presents enablement as a single per-plugin choice, but it is
  // persisted on every (plugin, namespace) row and the server merges rows
  // with true-wins semantics. Writing it only to the saved namespace would
  // let a stale `true` on another row silently override a disable, so after
  // a save we rewrite every OTHER existing row with the same enabled value,
  // preserving that row's config and position. Rows that do not exist stay
  // absent: they contribute nothing to the server-side merge.
  const propagateEnabled = useCallback(
    async (
      savedNamespace: string,
      enabled: boolean | null,
    ): Promise<{ error?: unknown }> => {
      for (const schema of schemas) {
        const namespace = schema.namespace;
        if (namespace === savedNamespace) continue;

        try {
          if (scope.scope === 'contest') {
            const path = {
              id: scope.contestId,
              plugin_id: pluginId,
              namespace,
            };
            const { data: row, error: getError } = await apiClient.GET(
              '/contests/{id}/config/{plugin_id}/{namespace}',
              { params: { path } },
            );
            if (getError) {
              // No row for this namespace is fine; anything else must fail
              // the save so the admin knows enablement is inconsistent.
              if (parseApiError(getError)?.code === 'NOT_FOUND') continue;
              return { error: getError };
            }
            if (!row || (row.enabled ?? null) === enabled) continue;
            const { error } = await apiClient.PUT(
              '/contests/{id}/config/{plugin_id}/{namespace}',
              {
                params: { path },
                body: { config: row.config ?? {}, enabled },
              },
            );
            if (error) return { error };
          } else if (scope.scope === 'problem') {
            const path = {
              id: scope.problemId,
              plugin_id: pluginId,
              namespace,
            };
            const { data: row, error: getError } = await apiClient.GET(
              '/problems/{id}/config/{plugin_id}/{namespace}',
              { params: { path } },
            );
            if (getError) {
              if (parseApiError(getError)?.code === 'NOT_FOUND') continue;
              return { error: getError };
            }
            if (!row || (row.enabled ?? null) === enabled) continue;
            const { error } = await apiClient.PUT(
              '/problems/{id}/config/{plugin_id}/{namespace}',
              {
                params: { path },
                body: { config: row.config ?? {}, enabled },
              },
            );
            if (error) return { error };
          }
        } catch (error) {
          return { error };
        }
      }
      return {};
    },
    [schemas, scope, apiClient, pluginId],
  );

  const callbacksByNamespace = useMemo(() => {
    if (!showEnabledToggle) return rawCallbacks;
    return Object.fromEntries(
      Object.entries(rawCallbacks).map(([ns, cbs]) => [
        ns,
        {
          ...cbs,
          putConfig: async (config: Record<string, unknown>) => {
            const enabledValue = enabledRef.current;
            const enabled = enabledValue === 'unset' ? null : enabledValue;
            const result = await (
              cbs.putConfig as (
                c: Record<string, unknown>,
                e?: boolean | null,
              ) => Promise<{
                error?: unknown;
                config?: Record<string, unknown>;
              }>
            )(config, enabled);
            if (result.error) return result;
            const propagated = await propagateEnabled(ns, enabled);
            return { ...propagated, config: result.config };
          },
        },
      ]),
    );
  }, [rawCallbacks, showEnabledToggle, propagateEnabled]);

  const enabledToggle = showEnabledToggle ? (
    <div className="rounded-lg border p-3 space-y-2">
      <Label className="text-sm font-medium">
        {t('plugins.config.pluginStatus')}
      </Label>
      <div className="grid grid-cols-3 rounded-lg border border-border overflow-hidden bg-muted text-center divide-x divide-border">
        {(
          [
            { key: INHERIT, label: t('plugins.config.inherit') },
            { key: true, label: t('plugins.config.enabledLabel') },
            { key: false, label: t('plugins.config.disabledLabel') },
          ] as const
        ).map((opt) => {
          const isCurrent = enabled === opt.key;
          return (
            <button
              key={String(opt.key)}
              type="button"
              onClick={() => handleEnabledChange(opt.key as 'unset' | boolean)}
              className={`py-2 px-2 text-xs border-none transition-all duration-150 cursor-pointer ${
                isCurrent
                  ? 'bg-card font-semibold opacity-100'
                  : 'bg-transparent opacity-60 hover:opacity-80'
              }`}
            >
              {opt.label}
            </button>
          );
        })}
      </div>
      <p className="text-[11px] text-muted-foreground m-0">
        {enabled === 'unset'
          ? t('plugins.config.inheritHint')
          : enabled
            ? t('plugins.config.enabledHint')
            : t('plugins.config.disabledHint')}
      </p>
    </div>
  ) : null;

  if (cascade.status === 'error') {
    return <QueryErrorState state={cascade} failure={t('config.loadFailed')} />;
  }
  if (cascade.status === 'loading') return <QueryLoading />;
  const refreshFailed =
    (cascade.status === 'data' || cascade.status === 'empty') &&
    cascade.refreshError != null ? (
      <RefreshFailedNotice retry={cascade.retry} />
    ) : null;

  if (schemas.length === 1) {
    return (
      <div className="space-y-4">
        {refreshFailed}
        {enabledToggle}
        <ConfigForm
          schema={schemas[0]}
          open={open}
          pluginId={pluginId}
          scope={scope}
          inherited={inheritedByNamespace[schemas[0].namespace]}
          {...callbacksByNamespace[schemas[0].namespace]}
          invalidateQueryKeys={invalidateKeys}
        />
      </div>
    );
  }

  return (
    <div className="space-y-4">
      {refreshFailed}
      {enabledToggle}
      <Tabs value={activeNs} onValueChange={setActiveNs}>
        <TabsList>
          {schemas.map((s) => (
            <TabsTrigger key={s.namespace} value={s.namespace}>
              {/* A short title: the description shows below, in full. */}
              {pluginText(
                pluginKeys.configTitle(pluginId, s.namespace),
                (s.json_schema as { title?: string }).title ?? s.namespace,
              )}
            </TabsTrigger>
          ))}
        </TabsList>
        {schemas.map((s) => (
          <TabsContent key={s.namespace} value={s.namespace}>
            <ConfigForm
              schema={s}
              open={open && activeNs === s.namespace}
              pluginId={pluginId}
              scope={scope}
              inherited={inheritedByNamespace[s.namespace]}
              {...callbacksByNamespace[s.namespace]}
              invalidateQueryKeys={invalidateKeys}
            />
          </TabsContent>
        ))}
      </Tabs>
    </div>
  );
}
