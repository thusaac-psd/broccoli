import {
  pluginKeys,
  useFormat,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import type { PluginDetail } from '@broccoli/web-sdk/plugin';
import { Badge, Button, Switch } from '@broccoli/web-sdk/ui';
import {
  Globe,
  Loader2,
  Package,
  RefreshCw,
  Server,
  Settings,
  Upload,
} from 'lucide-react';
import { useState } from 'react';

import { ResourceConfigDialog } from '@/components/config';

import { fleetFailures, fleetFailureText } from '../fleet';
import { PluginFleetBadge } from './PluginFleetBadge';

/** One plugin as a row of the plugins list (an `li` of a `ul`). */
export function PluginRow({
  plugin,
  toggling,
  reloading = false,
  onToggle,
  onReload,
  onClick,
  selected,
  onSelectedChange,
}: {
  plugin: PluginDetail;
  /** Whether the plugin is picked for a bulk action; no checkbox when unset. */
  selected?: boolean;
  onSelectedChange?: (selected: boolean) => void;
  toggling: boolean;
  reloading?: boolean;
  onToggle: (plugin: PluginDetail, enable: boolean) => void;
  onReload?: (plugin: PluginDetail) => void;
  onClick?: (plugin: PluginDetail) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const pluginText = usePluginText();
  const name = pluginText(pluginKeys.name(plugin.id), plugin.name);
  const [configOpen, setConfigOpen] = useState(false);
  // The fleet-wide desired state, not whether the server that answered has
  // it loaded: a plugin enabled but failing to load is still enabled.
  const isEnabled = plugin.enabled;
  const failed = plugin.fleet.state === 'failed';
  const failures = fleetFailures(plugin.fleet);
  // Settings can be filled in before a plugin is turned on; the switch for
  // problems and contests is there once it runs.
  const configurable =
    isEnabled ||
    plugin.config_schemas?.some((schema) => schema.scopes.includes('plugin'));

  return (
    <>
      <li
        className={`flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2 sm:flex-nowrap${onClick ? ' cursor-pointer hover:bg-muted/50' : ''}${selected ? ' bg-primary/5' : ''}`}
        onClick={() => onClick?.(plugin)}
      >
        {onSelectedChange && (
          <input
            type="checkbox"
            aria-label={t('table.selectRow', { name })}
            checked={selected ?? false}
            onClick={(e) => e.stopPropagation()}
            onChange={(e) => onSelectedChange(e.currentTarget.checked)}
            className="h-4 w-4 shrink-0 cursor-pointer rounded border-muted-foreground/40 accent-primary"
          />
        )}
        <div className="min-w-0 flex-1 basis-48 sm:basis-0">
          <div className="flex min-w-0 items-baseline gap-2">
            <span className="truncate text-sm font-medium">{name}</span>
            <span className="min-w-0 truncate font-mono text-xs text-muted-foreground">
              {plugin.id}
              {plugin.version &&
                ` ${t('common.version', { version: plugin.version })}`}
            </span>
          </div>
          {failed ? (
            <p
              className="line-clamp-2 break-words text-xs text-destructive"
              title={failures.flatMap((f) => f.errors).join('\n') || undefined}
            >
              {failures.length > 0
                ? fleetFailureText(failures, t, format.list)
                : t('plugins.fleet.notInstalled')}
            </p>
          ) : (
            plugin.description && (
              <p className="truncate text-xs text-muted-foreground">
                {pluginText(
                  pluginKeys.description(plugin.id),
                  plugin.description,
                )}
              </p>
            )
          )}
        </div>
        <div className="flex shrink-0 flex-wrap items-center gap-1">
          <PluginFleetBadge fleet={plugin.fleet} />
          <PluginSourceBadge kind={plugin.source.kind} />
          {plugin.has_server && (
            <Badge variant="outline" className="gap-1 text-xs">
              <Server className="h-3 w-3" />
              {t('plugins.component.server')}
            </Badge>
          )}
          {plugin.has_web && (
            <Badge variant="outline" className="gap-1 text-xs">
              <Globe className="h-3 w-3" />
              {t('plugins.component.web')}
            </Badge>
          )}
        </div>
        <div
          className="ml-auto flex shrink-0 items-center gap-1"
          onClick={(e) => e.stopPropagation()}
        >
          {configurable && (
            <Button
              variant="ghost"
              size="icon"
              className="h-8 w-8"
              onClick={() => setConfigOpen(true)}
              aria-label={t('plugins.configure')}
              title={t('plugins.configure')}
            >
              <Settings className="h-4 w-4" />
            </Button>
          )}
          {isEnabled && onReload && (
            <Button
              variant="ghost"
              size="icon"
              className="h-8 w-8"
              onClick={() => onReload(plugin)}
              disabled={reloading || toggling}
              aria-label={failed ? t('plugins.retry') : t('plugins.reload')}
              title={failed ? t('plugins.retry') : t('plugins.reload')}
            >
              {reloading ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <RefreshCw className="h-4 w-4" />
              )}
            </Button>
          )}
          {toggling && (
            <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" />
          )}
          <Switch
            checked={isEnabled}
            disabled={toggling || reloading}
            onCheckedChange={(checked) => onToggle(plugin, checked)}
            aria-label={
              isEnabled
                ? t('plugins.disable', { name })
                : t('plugins.enable', { name })
            }
          />
        </div>
      </li>
      {configurable && (
        <ResourceConfigDialog
          scope={{ scope: 'plugin', pluginId: plugin.id }}
          resourceLabel={plugin.name}
          open={configOpen}
          onOpenChange={setConfigOpen}
        />
      )}
    </>
  );
}

/** Where the fleet takes the plugin's files from. */
export function PluginSourceBadge({
  kind,
}: {
  kind: PluginDetail['source']['kind'];
}) {
  const { t } = useTranslation();
  const Icon = kind === 'upload' ? Upload : Package;
  return (
    <Badge variant="outline" className="gap-1 text-xs">
      <Icon className="h-3 w-3" />
      {t(`plugins.source.${kind}`)}
    </Badge>
  );
}
