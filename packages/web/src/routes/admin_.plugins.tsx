import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState, useSelection } from '@broccoli/web-sdk/hooks';
import {
  pluginKeys,
  useFormat,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import {
  SITE_CHANNEL,
  useAnnounceChange,
  useLiveQuery,
} from '@broccoli/web-sdk/live';
import { PLUGIN_MANAGE } from '@broccoli/web-sdk/permissions';
import type {
  PluginDetail,
  PluginFullDetail,
  UploadRemoval,
} from '@broccoli/web-sdk/plugin';
import { usePluginRegistry } from '@broccoli/web-sdk/plugin';
import {
  BulkActionBar,
  Button,
  Checkbox,
  FilterBar,
  FilterDropdown,
  QueryErrorState,
  SearchInput,
  Skeleton,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import {
  ListFilter,
  Loader2,
  Power,
  PowerOff,
  RefreshCw,
  Upload,
} from 'lucide-react';
import { useCallback, useState } from 'react';
import { useSearchParams } from 'react-router';
import { toast } from 'sonner';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { keptLine, namesLine } from '@/features/admin/bulk-outcome';
import { PluginDetailDialog } from '@/features/plugin/components/PluginDetailDialog';
import { PluginRow } from '@/features/plugin/components/PluginRow';
import { PluginUploadDialog } from '@/features/plugin/components/PluginUploadDialog';
import { RunningContests } from '@/features/plugin/components/RunningContests';
import {
  filterPlugins,
  PLUGIN_STATUSES,
  pluginStatusOf,
} from '@/features/plugin/filter';
import type { MessageKey } from '@/lib/i18n/catalog';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

type BulkPluginAction = 'enable' | 'disable' | 'reload';

const BULK_DONE = {
  enable: 'plugins.bulk.enabled',
  disable: 'plugins.bulk.disabled',
  reload: 'plugins.bulk.reloaded',
} as const satisfies Record<BulkPluginAction, MessageKey>;

export const handle: RouteHandle = pageTitle('plugins.title');

export default function PluginsPage() {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const [searchParams, setSearchParams] = useSearchParams();

  const [togglingIds, setTogglingIds] = useState<Set<string>>(() => new Set());
  const [reloadingIds, setReloadingIds] = useState<Set<string>>(
    () => new Set(),
  );
  const [isReloadingAll, setIsReloadingAll] = useState(false);
  const [uploadOpen, setUploadOpen] = useState(false);
  const [removingUploadId, setRemovingUploadId] = useState<string | null>(null);
  const detailPluginId = searchParams.get('plugin');
  const { unloadPlugin, reloadPlugin, reloadAllPlugins } = usePluginRegistry();

  const setDetailPluginId = useCallback(
    (pluginId: string | null) => {
      const nextParams = new URLSearchParams(searchParams);

      if (pluginId) {
        nextParams.set('plugin', pluginId);
      } else {
        nextParams.delete('plugin');
      }

      setSearchParams(nextParams);
    },
    [searchParams, setSearchParams],
  );

  // Gate the fetch on the same permission as the render guard below: the hook
  // runs before the early Unauthorized return, so without this an unauthorized
  // viewer would 403 on /admin/plugins.
  const canManagePlugins = !!user?.permissions.includes(PLUGIN_MANAGE);
  const [confirm, confirmDialog] = useConfirmDialog();
  const format = useFormat();
  const pluginText = usePluginText();

  const pluginsQuery = useLiveQuery({
    queryKey: ['admin-plugins'],
    enabled: canManagePlugins,
    // Other servers apply a change within a few seconds, each telling
    // `plugins` as its report changes. The page also keeps polling while any
    // plugin is still converging, at the same pace live or not: a server
    // that stops reporting leaves the fleet by its lapsed heartbeat, which
    // no event tells.
    pace: (plugins: PluginDetail[] | undefined) =>
      plugins?.some((p) => p.fleet.state === 'pending') ? 3000 : false,
    live: {
      channel: SITE_CHANNEL,
      livePace: null,
    },
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/plugins');
      if (error) throw error;
      return data;
    },
  });
  const { data: plugins } = pluginsQuery;
  const pluginsState = useQueryState(pluginsQuery);
  const isLoading = pluginsState.status === 'loading';

  const { data: uploadPolicy } = useQuery({
    queryKey: ['admin-plugin-upload-policy'],
    enabled: canManagePlugins,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/plugins/upload');
      if (error) throw error;
      return data;
    },
  });

  const invalidatePluginQueries = useCallback(() => {
    void announceChange('plugins');
  }, [announceChange]);

  const applyToggle = useCallback(
    async (plugin: PluginDetail, enable: boolean) => {
      setTogglingIds((prev) => new Set(prev).add(plugin.id));
      try {
        const endpoint = enable
          ? '/admin/plugins/{id}/enable'
          : '/admin/plugins/{id}/disable';

        const { error } = await apiClient.POST(endpoint, {
          params: { path: { id: plugin.id } },
        });

        // Refresh either way: a rejected toggle may mean the page was stale.
        invalidatePluginQueries();
        if (error) {
          toast.error(errorMessage(error, t('validation.pluginToggleError')));
        } else if (plugin.has_web) {
          // Plugins load when the app opens, so this page takes one enabled
          // since then itself. The switch does not wait for its bundle.
          if (enable) void reloadPlugin(plugin.id);
          else void unloadPlugin(plugin.id);
        }
      } finally {
        setTogglingIds((prev) => {
          const next = new Set(prev);
          next.delete(plugin.id);
          return next;
        });
      }
    },
    [
      errorMessage,
      apiClient,
      invalidatePluginQueries,
      reloadPlugin,
      unloadPlugin,
      t,
    ],
  );

  // Disabling stops the contests in a format the plugin provides from
  // accepting and judging submissions, so it is confirmed against the
  // contests running now. When those cannot be read, the dialog says so
  // rather than implying there are none.
  const handleToggle = useCallback(
    async (plugin: PluginDetail, enable: boolean) => {
      if (enable) return applyToggle(plugin, true);
      const { data, error } = await apiClient.GET(
        '/admin/plugins/{id}/dependents',
        { params: { path: { id: plugin.id } } },
      );
      const running = data?.running_contests ?? [];
      confirm({
        title: t('plugins.disableConfirm.title', {
          name: pluginText(pluginKeys.name(plugin.id), plugin.name),
        }),
        description: error ? (
          errorMessage(error, t('plugins.disableConfirm.unknownContests'))
        ) : running.length === 0 ? (
          t('plugins.disableConfirm.noContests')
        ) : (
          <>
            {t('plugins.disableConfirm.runningContests', {
              count: running.length,
            })}
            <RunningContests contests={running} />
          </>
        ),
        confirmLabel: t('plugins.disableConfirm.confirm'),
        destructive: true,
        onConfirm: () => applyToggle(plugin, false),
      });
    },
    [apiClient, applyToggle, confirm, errorMessage, format, t],
  );

  // Reload on every server. Also the retry for a plugin that failed to load:
  // it is accepted while the plugin is enabled, wherever it failed.
  const handleReload = useCallback(
    async (pluginId: string) => {
      setReloadingIds((prev) => new Set(prev).add(pluginId));
      try {
        const { error } = await apiClient.POST('/admin/plugins/{id}/reload', {
          params: { path: { id: pluginId } },
        });

        if (error) {
          toast.error(errorMessage(error, t('plugins.reloadError')));
        } else {
          await reloadPlugin(pluginId);
        }
        // Refresh either way: a failed reload changes the reported state too.
        invalidatePluginQueries();
      } finally {
        setReloadingIds((prev) => {
          const next = new Set(prev);
          next.delete(pluginId);
          return next;
        });
      }
    },
    [errorMessage, apiClient, invalidatePluginQueries, reloadPlugin, t],
  );

  const handleReloadAll = useCallback(async () => {
    setIsReloadingAll(true);
    try {
      const { error } = await apiClient.POST('/admin/plugins/reload-all', {});

      if (error) {
        toast.error(errorMessage(error, t('plugins.reloadError')));
      } else {
        await reloadAllPlugins();
      }
      invalidatePluginQueries();
    } finally {
      setIsReloadingAll(false);
    }
  }, [errorMessage, apiClient, invalidatePluginQueries, reloadAllPlugins, t]);

  const handlePublished = useCallback(
    async (pluginId: string) => {
      invalidatePluginQueries();
      // Pick up the new version's web bundle, if it has one.
      await reloadPlugin(pluginId);
    },
    [invalidatePluginQueries, reloadPlugin],
  );

  const search = searchParams.get('q') ?? '';
  const status = pluginStatusOf(searchParams.get('status'));
  const setFilter = (key: 'q' | 'status', value: string) => {
    const nextParams = new URLSearchParams(searchParams);
    if (value === '' || (key === 'status' && value === 'all')) {
      nextParams.delete(key);
    } else {
      nextParams.set(key, value);
    }
    setSearchParams(nextParams, { replace: true });
  };
  const [selected, setSelected] = useSelection<string>([search, status]);
  const [bulkRunning, setBulkRunning] = useState<BulkPluginAction | null>(null);
  const shownName = (plugin: PluginDetail) =>
    pluginText(pluginKeys.name(plugin.id), plugin.name);

  // Runs `action` on each picked plugin in turn, then says how many it
  // changed and names each one it could not, with why.
  const runBulk = async (action: BulkPluginAction, picked: PluginDetail[]) => {
    setBulkRunning(action);
    const done: string[] = [];
    const failed: { name: string; reason: string }[] = [];
    try {
      for (const plugin of picked) {
        // A request that never got an answer counts against its plugin
        // alone: the rest still run, and the summary still shows.
        const error = await apiClient
          .POST(
            action === 'enable'
              ? '/admin/plugins/{id}/enable'
              : action === 'disable'
                ? '/admin/plugins/{id}/disable'
                : '/admin/plugins/{id}/reload',
            { params: { path: { id: plugin.id } } },
          )
          .then(
            (result) => result.error,
            (thrown: unknown) => thrown,
          );
        if (error) {
          failed.push({
            name: shownName(plugin),
            reason: errorMessage(error, t('admin.bulk.reason.refused')),
          });
          continue;
        }
        if (action === 'disable' && plugin.has_web) unloadPlugin(plugin.id);
        // As for one plugin: loaded here, and not waited for.
        if (action === 'enable' && plugin.has_web) void reloadPlugin(plugin.id);
        if (action === 'reload') {
          // Reloaded on the server; this page still shows the old version
          // until it loads the new one.
          const loaded = await reloadPlugin(plugin.id).then(
            () => true,
            () => false,
          );
          if (!loaded) {
            failed.push({
              name: shownName(plugin),
              reason: t('plugins.bulk.pageNotRefreshed'),
            });
            continue;
          }
        }
        done.push(plugin.id);
      }
    } finally {
      invalidatePluginQueries();
      setBulkRunning(null);
    }
    if (done.length > 0) {
      toast.success(t(BULK_DONE[action], { count: done.length }));
    }
    if (failed.length > 0) {
      toast.warning(
        t('plugins.bulk.failed', {
          count: failed.length,
          names: keptLine(
            failed.map((f, i) => ({ id: i, ...f })),
            (k) => t('admin.bulk.keptItem', { name: k.name, reason: k.reason }),
            format.list,
            (count) => t('admin.bulk.keptMore', { count }),
          ),
        }),
      );
    }
    setSelected((prev) => {
      const next = new Set(prev);
      for (const id of done) next.delete(id);
      return next;
    });
  };

  // Disabling stops the contests in the formats they provide, so it is
  // confirmed against the contests running now, as for one plugin.
  const confirmBulkDisable = async (picked: PluginDetail[]) => {
    const answers = await Promise.all(
      picked.map((plugin) =>
        apiClient.GET('/admin/plugins/{id}/dependents', {
          params: { path: { id: plugin.id } },
        }),
      ),
    );
    const unknown = answers.some((a) => a.error);
    const running = new Map<number, { id: number; title: string }>();
    for (const answer of answers) {
      for (const contest of answer.data?.running_contests ?? []) {
        running.set(contest.id, contest);
      }
    }
    confirm({
      title: t('plugins.bulk.disableTitle', { count: picked.length }),
      description: unknown
        ? t('plugins.bulk.unknownContests')
        : running.size === 0
          ? t('plugins.bulk.noContests')
          : t('plugins.bulk.runningContests', {
              count: running.size,
              contests: namesLine(
                [...running.values()].map((c) => c.title),
                format.list,
                (count) => t('admin.bulk.keptMore', { count }),
              ),
            }),
      confirmLabel: t('plugins.bulk.disableAction', { count: picked.length }),
      destructive: true,
      onConfirm: () => runBulk('disable', picked),
    });
  };

  const applyRemoveUpload = useCallback(
    async (pluginId: string, expect: UploadRemoval) => {
      setRemovingUploadId(pluginId);
      try {
        const { data, error } = await apiClient.DELETE(
          '/admin/plugins/{id}/upload',
          { params: { path: { id: pluginId }, query: { expect } } },
        );
        if (error || !data) {
          toast.error(
            errorMessage(error, t('plugins.detail.removeUploadError')),
          );
        } else {
          toast.success(
            t(
              data.outcome === 'removed'
                ? 'plugins.detail.uploadRemoved'
                : 'plugins.detail.uploadReplacedByBundle',
            ),
          );
          if (data.outcome === 'removed') {
            unloadPlugin(pluginId);
            setDetailPluginId(null);
          } else {
            await reloadPlugin(pluginId);
          }
        }
        invalidatePluginQueries();
      } finally {
        setRemovingUploadId(null);
      }
    },
    [
      errorMessage,
      apiClient,
      invalidatePluginQueries,
      reloadPlugin,
      setDetailPluginId,
      t,
      unloadPlugin,
    ],
  );

  // Without a bundled copy the plugin goes altogether, and with it what its
  // running contests need: unlike a disabled plugin's, their submissions
  // still waiting to be judged fail. So it is confirmed against them.
  const handleRemoveUpload = async (plugin: PluginFullDetail) => {
    const { bundled } = plugin.source;
    const dependents = bundled
      ? null
      : await apiClient.GET('/admin/plugins/{id}/dependents', {
          params: { path: { id: plugin.id } },
        });
    const running = dependents?.data?.running_contests ?? [];
    confirm({
      title: t('plugins.detail.removeUploadTitle', {
        name: pluginText(pluginKeys.name(plugin.id), plugin.name),
      }),
      description: bundled ? (
        t('plugins.detail.removeUploadToBundle')
      ) : (
        <>
          {t('plugins.detail.removeUploadDeletes')}
          {dependents?.error ? (
            <span className="mt-2 block text-destructive">
              {t('plugins.disableConfirm.unknownContests')}
            </span>
          ) : running.length > 0 ? (
            <>
              <span className="mt-2 block text-destructive">
                {t('plugins.detail.removeUploadContests', {
                  count: running.length,
                })}
              </span>
              <RunningContests contests={running} />
            </>
          ) : null}
        </>
      ),
      confirmLabel: t('plugins.detail.removeUploadConfirm'),
      destructive: true,
      // The outcome this confirmation describes: the server refuses if it
      // would do the other.
      onConfirm: () =>
        applyRemoveUpload(plugin.id, bundled ? 'bundle_restored' : 'removed'),
    });
  };

  if (!canManagePlugins) {
    return <Unauthorized />;
  }

  return (
    <PageLayout
      pageId="plugins"
      title={t('plugins.title')}
      actions={
        <div className="flex gap-2">
          <Button
            variant="outline"
            size="sm"
            onClick={() => setUploadOpen(true)}
            disabled={!uploadPolicy?.enabled}
            title={
              uploadPolicy && !uploadPolicy.enabled
                ? t('plugins.upload.disabled')
                : undefined
            }
          >
            <Upload className="h-4 w-4 mr-2" />
            {t('plugins.upload.button')}
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={handleReloadAll}
            disabled={isReloadingAll || isLoading}
          >
            {isReloadingAll ? (
              <Loader2 className="h-4 w-4 animate-spin mr-2" />
            ) : (
              <RefreshCw className="h-4 w-4 mr-2" />
            )}
            {t('plugins.reloadAll')}
          </Button>
        </div>
      }
    >
      {isLoading && (
        <div className="divide-y rounded-lg border">
          {Array.from({ length: 6 }).map((_, i) => (
            <div
              key={`skeleton-${String(i)}`}
              className="space-y-1.5 px-3 py-2"
            >
              <Skeleton className="h-4 w-40" />
              <Skeleton className="h-3 w-72" />
            </div>
          ))}
        </div>
      )}

      {pluginsState.status === 'error' && (
        <QueryErrorState
          state={pluginsState}
          failure={t('plugins.loadError')}
        />
      )}

      {plugins && plugins.length === 0 && (
        <p className="text-sm text-muted-foreground">{t('plugins.empty')}</p>
      )}

      {plugins && plugins.length > 0 && (
        <FilterBar
          active={search !== '' || status !== 'all'}
          onClear={() => {
            const nextParams = new URLSearchParams(searchParams);
            nextParams.delete('q');
            nextParams.delete('status');
            setSearchParams(nextParams, { replace: true });
          }}
          search={
            <SearchInput
              type="search"
              value={search}
              onChange={(next) => setFilter('q', next)}
              placeholder={t('plugins.filter.search')}
            />
          }
        >
          <FilterDropdown
            icon={<ListFilter className="h-4 w-4" />}
            value={status}
            options={PLUGIN_STATUSES.map((s) => ({
              value: s,
              label: t(`plugins.filter.${s}`),
            }))}
            onChange={(next) => setFilter('status', next)}
          />
        </FilterBar>
      )}

      {selected.size > 0 && plugins && (
        <div>
          <BulkActionBar
            selectedCount={selected.size}
            onClear={() => setSelected(new Set())}
          >
            {(() => {
              const picked = plugins.filter((p) => selected.has(p.id));
              const toEnable = picked.filter((p) => !p.enabled);
              const enabled = picked.filter((p) => p.enabled);
              return (
                <>
                  <Button
                    variant="outline"
                    className="h-8 gap-1"
                    disabled={bulkRunning !== null || toEnable.length === 0}
                    onClick={() => runBulk('enable', toEnable)}
                  >
                    {bulkRunning === 'enable' ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Power className="h-3.5 w-3.5" />
                    )}
                    {t('plugins.bulk.enable', { count: toEnable.length })}
                  </Button>
                  <Button
                    variant="outline"
                    className="h-8 gap-1"
                    disabled={bulkRunning !== null || enabled.length === 0}
                    onClick={() => runBulk('reload', enabled)}
                  >
                    {bulkRunning === 'reload' ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <RefreshCw className="h-3.5 w-3.5" />
                    )}
                    {t('plugins.bulk.reload', { count: enabled.length })}
                  </Button>
                  <Button
                    variant="outline"
                    className="h-8 gap-1 text-destructive hover:text-destructive"
                    disabled={bulkRunning !== null || enabled.length === 0}
                    onClick={() => confirmBulkDisable(enabled)}
                  >
                    {bulkRunning === 'disable' ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <PowerOff className="h-3.5 w-3.5" />
                    )}
                    {t('plugins.bulk.disable', { count: enabled.length })}
                  </Button>
                </>
              );
            })()}
          </BulkActionBar>
        </div>
      )}

      {plugins &&
        plugins.length > 0 &&
        filterPlugins(plugins, search, status, shownName).length === 0 && (
          <p className="text-sm text-muted-foreground">
            {t('plugins.filter.noMatches')}
          </p>
        )}

      {plugins &&
        filterPlugins(plugins, search, status, shownName).length > 0 && (
          <ul className="divide-y overflow-hidden rounded-lg border">
            <SelectAllRow
              ids={filterPlugins(plugins, search, status, shownName).map(
                (p) => p.id,
              )}
              selected={selected}
              onChange={setSelected}
            />
            {filterPlugins(plugins, search, status, shownName).map((plugin) => (
              <PluginRow
                key={plugin.id}
                plugin={plugin}
                selected={selected.has(plugin.id)}
                onSelectedChange={(checked) =>
                  setSelected((prev) => {
                    const next = new Set(prev);
                    if (checked) next.add(plugin.id);
                    else next.delete(plugin.id);
                    return next;
                  })
                }
                toggling={togglingIds.has(plugin.id)}
                reloading={reloadingIds.has(plugin.id)}
                onToggle={handleToggle}
                onReload={(p) => handleReload(p.id)}
                onClick={(p) => setDetailPluginId(p.id)}
              />
            ))}
          </ul>
        )}
      <PluginDetailDialog
        pluginId={detailPluginId}
        open={!!detailPluginId}
        onRetry={handleReload}
        retrying={!!detailPluginId && reloadingIds.has(detailPluginId)}
        onRemoveUpload={handleRemoveUpload}
        removingUpload={!!detailPluginId && removingUploadId === detailPluginId}
        onOpenChange={(open) => {
          if (!open) {
            setDetailPluginId(null);
          }
        }}
      />
      <PluginUploadDialog
        open={uploadOpen}
        onOpenChange={setUploadOpen}
        onPublished={handlePublished}
      />
      {confirmDialog}
    </PageLayout>
  );
}

/**
 * The list's header row: one box that picks every plugin the filters show,
 * or clears them, and how many there are.
 */
function SelectAllRow({
  ids,
  selected,
  onChange,
}: {
  ids: string[];
  selected: ReadonlySet<string>;
  onChange: (next: ReadonlySet<string>) => void;
}) {
  const { t } = useTranslation();
  const picked = ids.filter((id) => selected.has(id)).length;
  const all = ids.length > 0 && picked === ids.length;
  return (
    <li className="flex items-center gap-3 bg-muted/40 px-3 py-2 text-xs text-muted-foreground">
      <Checkbox
        aria-label={t('table.selectPage')}
        checked={all ? true : picked > 0 ? 'indeterminate' : false}
        onCheckedChange={() => {
          const next = new Set(selected);
          for (const id of ids) {
            if (all) next.delete(id);
            else next.add(id);
          }
          onChange(next);
        }}
      />
      <span>
        {picked > 0
          ? t('plugins.list.selected', { count: picked, total: ids.length })
          : t('plugins.list.count', { count: ids.length })}
      </span>
    </li>
  );
}
