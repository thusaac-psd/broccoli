import {
  pluginKeys,
  useFormat,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import type { PluginDetail } from '@broccoli/web-sdk/plugin';
import {
  Badge,
  Button,
  Checkbox,
  Switch,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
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
        className={`flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2 lg:flex-nowrap${onClick ? ' cursor-pointer hover:bg-muted/50' : ''}${selected ? ' bg-primary/5' : ''}`}
        onClick={() => onClick?.(plugin)}
      >
        {onSelectedChange && (
          <Checkbox
            aria-label={t('table.selectRow', { name })}
            checked={selected ?? false}
            onClick={(e) => e.stopPropagation()}
            onCheckedChange={(checked) => onSelectedChange(checked === true)}
          />
        )}
        <div className="min-w-0 flex-1 basis-48 sm:basis-2/3 lg:basis-0">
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
          {/* Fixed slots, so each kind of badge lines up down the list. */}
          <span className="flex lg:w-24">
            <PluginSourceBadge kind={plugin.source.kind} />
          </span>
          <span className="flex empty:hidden lg:w-20 lg:empty:flex">
            {plugin.has_server && (
              <WithTooltip content={t('plugins.component.serverHint')}>
                <Badge variant="outline" className="gap-1 text-xs font-normal">
                  <Server className="h-3 w-3" />
                  {t('plugins.component.server')}
                </Badge>
              </WithTooltip>
            )}
          </span>
          <span className="flex empty:hidden lg:w-16 lg:empty:flex">
            {plugin.has_web && (
              <WithTooltip content={t('plugins.component.webHint')}>
                <Badge variant="outline" className="gap-1 text-xs font-normal">
                  <Globe className="h-3 w-3" />
                  {t('plugins.component.web')}
                </Badge>
              </WithTooltip>
            )}
          </span>
        </div>
        <div
          className="ml-auto flex shrink-0 items-center gap-1"
          onClick={(e) => e.stopPropagation()}
        >
          {/* Fixed slots, so the switches line up down the list. */}
          <span className="flex h-8 w-8">
            {configurable && (
              <WithTooltip content={t('plugins.configure')}>
                <Button
                  variant="ghost"
                  size="icon"
                  className="h-8 w-8"
                  onClick={() => setConfigOpen(true)}
                  aria-label={t('plugins.configure')}
                >
                  <Settings className="h-4 w-4" />
                </Button>
              </WithTooltip>
            )}
          </span>
          <span className="flex h-8 w-8 items-center justify-center">
            {toggling ? (
              <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" />
            ) : (
              isEnabled &&
              onReload && (
                <WithTooltip
                  content={failed ? t('plugins.retry') : t('plugins.reload')}
                >
                  <Button
                    variant="ghost"
                    size="icon"
                    className="h-8 w-8"
                    onClick={() => onReload(plugin)}
                    disabled={reloading || toggling}
                    aria-label={
                      failed ? t('plugins.retry') : t('plugins.reload')
                    }
                  >
                    {reloading ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <RefreshCw className="h-4 w-4" />
                    )}
                  </Button>
                </WithTooltip>
              )
            )}
          </span>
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
          resourceLabel={name}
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
    <WithTooltip content={t(`plugins.source.${kind}Hint`)}>
      <Badge variant="outline" className="gap-1 text-xs font-normal">
        <Icon className="h-3 w-3" />
        {t(`plugins.source.${kind}`)}
      </Badge>
    </WithTooltip>
  );
}
