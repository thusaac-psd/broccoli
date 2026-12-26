import { errorCodeKey, useApiClient } from '@broccoli/web-sdk/api';
import {
  loadedData,
  useQueryState,
  useRegistries,
} from '@broccoli/web-sdk/hooks';
import {
  pluginKeys,
  pluginName,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import type { PluginDetail } from '@broccoli/web-sdk/plugin';
import {
  PageContext,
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
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import {
  type ReactNode,
  use,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';

import { ConfigForm } from './ConfigForm';
import { contestPluginOrder } from './plugin-order';
import { PluginEnablementToggle } from './PluginEnablementToggle';
import { type ConfigEntry, useConfigCascade, useConfigList } from './queries';
import type { ConfigScope, InheritedConfig } from './types';
import {
  UnsavedEditsContext,
  useAfterTyping,
  useUnsavedForms,
} from './unsaved-edits';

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

export interface ResourceConfigDialogProps {
  scope: ConfigScope;
  resourceLabel: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The plugin's namespace the dialog opens on, instead of the first. */
  focus?: { pluginId: string; namespace: string };
  /**
   * The resource's own settings, shown as the first tab ahead of every
   * plugin's, and the tab the dialog opens on when no namespace is focused.
   */
  leading?: { label: string; content: ReactNode };
  /**
   * The type of the contest the settings are read in: the plugin that
   * provides it comes first, and one of other types alone is left out.
   */
  contestType?: string | null;
  /** The heading, in place of the generic configuration one. */
  title?: string;
}

/** The tab value of the resource's own settings; no plugin id has a colon. */
const LEADING_TAB = ':resource';
/** The tab that says the plugins' settings could not load. */
const PLUGINS_FAILED_TAB = ':plugins-failed';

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
        putConfig: async (config: Record<string, unknown>) => {
          const { data, error } = await apiClient.PUT(
            '/contests/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.contestId, plugin_id: pluginId, namespace },
              },
              body: { config },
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
        putConfig: async (config: Record<string, unknown>) => {
          const { data, error } = await apiClient.PUT(
            '/problems/{id}/config/{plugin_id}/{namespace}',
            {
              params: {
                path: { id: scope.problemId, plugin_id: pluginId, namespace },
              },
              body: { config },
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
      );
  }, [plugins, scopePluginId]);
  return { schemas, query };
}

export function ResourceConfigDialog({
  scope,
  resourceLabel,
  open,
  onOpenChange,
  focus,
  leading,
  contestType,
  title,
}: ResourceConfigDialogProps) {
  const { t, locale } = useTranslation();
  const pluginText = usePluginText();
  const apiClient = useApiClient();

  // For plugin scope, use admin endpoint
  const { schemas: pluginSchemas, query: pluginsQuery } = usePluginScopeSchemas(
    apiClient,
    scope,
    open,
  );

  // For resource scopes, use self-describing config list endpoint
  const configQuery = useConfigList(apiClient, scope, open);
  const configEntries = configQuery.data ?? EMPTY_CONFIG_ENTRIES;

  const scopeKind = scope.scope;
  // The query the schema list comes from, so a failed or unfinished load is
  // never shown as "no settings".
  const source = useQueryState<unknown>(
    scopeKind === 'plugin' ? pluginsQuery : configQuery,
  );
  const typeProviders = useRegistries().data?.contest_type_handlers;
  const focusPlugin = focus?.pluginId;
  const focusNamespace = focus?.namespace;
  const pluginsWithSchemas = useMemo(() => {
    if (scopeKind === 'plugin') return pluginSchemas;
    const byId = new Map(
      configEntriesToPluginSchemas(configEntries).map((p) => [p.pluginId, p]),
    );
    const order = contestPluginOrder(
      configEntries,
      typeProviders ?? [],
      contestType,
      (id) => pluginText(pluginKeys.name(id), id),
      (a, b) => a.localeCompare(b, locale),
    );
    // A link to a plugin's settings always finds them.
    if (focusPlugin && !order.includes(focusPlugin)) order.push(focusPlugin);
    return order.flatMap((id) => byId.get(id) ?? []);
  }, [
    scopeKind,
    pluginSchemas,
    configEntries,
    typeProviders,
    contestType,
    focusPlugin,
    pluginText,
    locale,
  ]);

  const [activePlugin, setActivePlugin] = useState('');
  const [activeNamespace, setActiveNamespace] = useState('');

  // Each opening on a namespace shows that namespace; any other opening
  // shows the resource's own settings first.
  const hasLeading = leading !== undefined;
  useEffect(() => {
    if (!open) return;
    if (focusPlugin && focusNamespace) {
      setActivePlugin(focusPlugin);
      setActiveNamespace(focusNamespace);
    } else if (hasLeading) {
      setActivePlugin(LEADING_TAB);
    }
  }, [open, focusPlugin, focusNamespace, hasLeading]);

  // Initialize/repair the selection without ever clobbering a valid one:
  // only fall back to the first plugin when the current selection is empty
  // or no longer present (e.g. the dialog was reused for another resource).
  useEffect(() => {
    if (!open || pluginsWithSchemas.length === 0) return;
    if (activePlugin === LEADING_TAB) return;
    const current = pluginsWithSchemas.find((e) => e.pluginId === activePlugin);
    if (!current) {
      // The namespace the dialog was opened on, else the first one.
      const focused = pluginsWithSchemas.find(
        (e) => e.pluginId === focusPlugin,
      );
      const next = focused ?? pluginsWithSchemas[0];
      setActivePlugin(next.pluginId);
      setActiveNamespace(
        focused?.schemas.some((s) => s.namespace === focusNamespace)
          ? (focusNamespace ?? '')
          : (next.schemas[0]?.namespace ?? ''),
      );
      return;
    }
    if (!current.schemas.some((s) => s.namespace === activeNamespace)) {
      setActiveNamespace(current.schemas[0]?.namespace ?? '');
    }
  }, [
    open,
    pluginsWithSchemas,
    activePlugin,
    activeNamespace,
    focusPlugin,
    focusNamespace,
  ]);

  // A plugin's form goes with its tab; the resource's own stays while
  // another tab shows, so only closing the sheet drops its edits.
  const [confirm, confirmDialog] = useConfirmDialog();
  const pluginForms = useUnsavedForms();
  const ownForms = useUnsavedForms();
  const afterTyping = useAfterTyping();
  const askToLeave = (unsaved: () => boolean, leave: () => void) =>
    afterTyping(() => {
      if (!unsaved()) {
        leave();
        return;
      }
      confirm({
        title: t('admin.editor.unsaved.title'),
        description: t('config.unsaved.description'),
        confirmLabel: t('admin.editor.unsaved.leave'),
        destructive: true,
        onConfirm: leave,
      });
    });

  // The sheet also closes when the page changes, which has already left.
  const page = use(PageContext);
  const openedOn = useRef(page);
  useEffect(() => {
    if (open) openedOn.current = page;
    // Only an opening counts: the page changing is what is compared.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);
  const changeOpen = (next: boolean) => {
    if (next || openedOn.current !== page) onOpenChange(next);
    else {
      askToLeave(
        () => pluginForms.any() || ownForms.any(),
        () => onOpenChange(false),
      );
    }
  };

  const selectTab = (v: string) =>
    askToLeave(pluginForms.any, () => {
      setActivePlugin(v);
      const entry = pluginsWithSchemas.find((e) => e.pluginId === v);
      if (entry) setActiveNamespace(entry.schemas[0]?.namespace ?? '');
    });
  const selectNamespace = (namespace: string) =>
    askToLeave(pluginForms.any, () => setActiveNamespace(namespace));
  // Each plugin's tab, ready once its settings load.
  const loadedPlugins =
    loadedData(source) === undefined ? [] : pluginsWithSchemas;
  const pluginTriggers = loadedPlugins.map((entry) => (
    <TabsTrigger key={entry.pluginId} value={entry.pluginId}>
      {pluginText(pluginKeys.name(entry.pluginId), entry.pluginId)}
    </TabsTrigger>
  ));
  const pluginContents = loadedPlugins.map((entry) => (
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
          activeNamespace={activeNamespace}
          onNamespaceChange={selectNamespace}
        />
      )}
    </TabsContent>
  ));

  return (
    <Sheet open={open} onOpenChange={changeOpen}>
      <SheetContent
        side="right"
        size="3xl"
        className="flex flex-col overflow-hidden p-0"
      >
        <SheetHeader className="shrink-0 border-b px-6 py-4">
          <SheetTitle>
            {title ?? t('config.title', { name: resourceLabel })}
          </SheetTitle>
          <SheetDescription>
            {title ? resourceLabel : t('config.description')}
          </SheetDescription>
        </SheetHeader>

        <UnsavedEditsContext value={pluginForms.track}>
          <div className="flex-1 overflow-y-auto px-6 py-5">
            {leading ? (
              <Tabs value={activePlugin} onValueChange={selectTab}>
                <TabsList className="h-auto flex-wrap">
                  <TabsTrigger value={LEADING_TAB}>{leading.label}</TabsTrigger>
                  {source.status === 'error' && (
                    <TabsTrigger value={PLUGINS_FAILED_TAB}>
                      {t('config.pluginsTab')}
                    </TabsTrigger>
                  )}
                  {pluginTriggers}
                </TabsList>
                {/* Kept mounted while another tab shows, so edits made here
                survive a look at a plugin's settings. */}
                <TabsContent
                  value={LEADING_TAB}
                  forceMount
                  className="data-[state=inactive]:hidden"
                >
                  <UnsavedEditsContext value={ownForms.track}>
                    {leading.content}
                  </UnsavedEditsContext>
                </TabsContent>
                {source.status === 'error' && (
                  <TabsContent value={PLUGINS_FAILED_TAB}>
                    <QueryErrorState
                      state={source}
                      failure={t('config.loadFailed')}
                    />
                  </TabsContent>
                )}
                {pluginContents}
              </Tabs>
            ) : source.status === 'error' ? (
              <QueryErrorState
                state={source}
                failure={t('config.loadFailed')}
              />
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
                  activeNamespace={activeNamespace || undefined}
                  onNamespaceChange={selectNamespace}
                />
              )
            ) : (
              <Tabs value={activePlugin} onValueChange={selectTab}>
                <TabsList className="h-auto flex-wrap">
                  {pluginTriggers}
                </TabsList>
                {pluginContents}
              </Tabs>
            )}
          </div>
        </UnsavedEditsContext>
        {confirmDialog}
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
  activeNamespace: controlledNamespace,
  onNamespaceChange,
}: {
  pluginId: string;
  schemas: ConfigSchemaResponse[];
  apiClient: ReturnType<typeof useApiClient>;
  scope: ConfigScope;
  open: boolean;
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
  const cascadeQuery = useConfigCascade(apiClient, scope, open);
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

  const enabledToggle = (
    <PluginEnablementToggle
      apiClient={apiClient}
      scope={scope}
      pluginId={pluginId}
    />
  );

  if (cascade.status === 'error') {
    return <QueryErrorState state={cascade} failure={t('config.loadFailed')} />;
  }
  if (cascade.status === 'loading') return <QueryLoading />;
  const refreshFailed =
    (cascade.status === 'data' || cascade.status === 'empty') &&
    cascade.refreshError != null ? (
      <RefreshFailedNotice retry={cascade.retry} />
    ) : null;

  if (schemas.length === 0) {
    return (
      <div className="space-y-4">
        {refreshFailed}
        {enabledToggle}
        <p className="text-sm text-muted-foreground">
          {t('config.noSchemasHere')}
        </p>
      </div>
    );
  }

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
          {...rawCallbacks[schemas[0].namespace]}
        />
      </div>
    );
  }

  return (
    <div className="space-y-4">
      {refreshFailed}
      {enabledToggle}
      <Tabs value={activeNs} onValueChange={setActiveNs}>
        <TabsList className="h-auto flex-wrap">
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
              {...rawCallbacks[s.namespace]}
            />
          </TabsContent>
        ))}
      </Tabs>
    </div>
  );
}
