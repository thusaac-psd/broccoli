import { errorCodeKey, useApiClient } from '@broccoli/web-sdk/api';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import {
  pluginKeys,
  pluginName,
  useFormat,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { configSourceName } from '@broccoli/web-sdk/plugin';
import {
  Badge,
  Button,
  Input,
  QueryErrorState,
  QueryLoading,
  ShowMoreList,
} from '@broccoli/web-sdk/ui';
import { Pencil, Search, Settings } from 'lucide-react';
import { useMemo, useState } from 'react';

import {
  type ConfigScope,
  ResourceConfigDialog,
  useConfigCascade,
  useConfigList,
} from '@/components/config';
import { isTextFiles, textFiles } from '@/components/config/text-files';
import { useFieldName } from '@/components/config/use-field-name';
import { valueText } from '@/components/config/utils';
import {
  type EffectiveField,
  type EffectiveNamespace,
  effectiveSettings,
} from '@/features/admin/effective-settings';

/**
 * Every plugin setting a resource reads, field by field, with the scope each
 * value comes from, and a button that opens the settings form. The values
 * are the server's cascade, the rule plugins read configs by, so what is
 * shown is what judging uses.
 */
export function EffectiveSettingsPanel({
  scope,
  resourceLabel,
}: {
  scope: ConfigScope;
  resourceLabel: string;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  // Open with no focus edits from the first namespace.
  const [editing, setEditing] = useState<
    { pluginId: string; namespace: string } | true | false
  >(false);
  const [filter, setFilter] = useState('');
  const titleOf = useNamespaceTitle();
  const listQuery = useConfigList(apiClient, scope);
  const cascadeQuery = useConfigCascade(apiClient, scope);
  const list = useQueryState(listQuery);
  const cascade = useQueryState(cascadeQuery);
  const settings = useMemo(
    () =>
      listQuery.data && cascadeQuery.data
        ? effectiveSettings(listQuery.data, cascadeQuery.data)
        : undefined,
    [listQuery.data, cascadeQuery.data],
  );

  return (
    <div className="space-y-4">
      <div className="flex items-start justify-between gap-4">
        <p className="text-sm text-muted-foreground">
          {t('admin.editor.settingsDescription')}
        </p>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => setEditing(true)}
        >
          <Settings className="h-4 w-4" />
          {t('admin.editor.editSettings')}
        </Button>
      </div>
      {list.status === 'error' ? (
        <QueryErrorState state={list} failure={t('config.loadFailed')} />
      ) : cascade.status === 'error' ? (
        <QueryErrorState state={cascade} failure={t('config.loadFailed')} />
      ) : !settings ? (
        <QueryLoading />
      ) : settings.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('config.noSchemas')}</p>
      ) : (
        <FilteredSettings
          settings={settings}
          filter={filter}
          setFilter={setFilter}
          titleOf={titleOf}
          onEdit={(namespace) =>
            setEditing({
              pluginId: namespace.pluginId,
              namespace: namespace.namespace,
            })
          }
        />
      )}
      <ResourceConfigDialog
        scope={scope}
        resourceLabel={resourceLabel}
        open={editing !== false}
        onOpenChange={(open) => setEditing(open)}
        focus={typeof editing === 'object' ? editing : undefined}
      />
    </div>
  );
}

/** Past this many configs, the panel offers a filter by name. */
const FILTER_FROM = 6;

/** A config as its settings form names it: its plugin and its tab. */
function useNamespaceTitle() {
  const { lookup } = useTranslation();
  const pluginText = usePluginText();
  return (settings: EffectiveNamespace) =>
    `${pluginName(lookup, settings.pluginId)} › ${pluginText(
      pluginKeys.configTitle(settings.pluginId, settings.namespace),
      settings.schema?.title ?? settings.namespace,
    )}`;
}

function FilteredSettings({
  settings,
  filter,
  setFilter,
  titleOf,
  onEdit,
}: {
  settings: readonly EffectiveNamespace[];
  filter: string;
  setFilter: (filter: string) => void;
  titleOf: (settings: EffectiveNamespace) => string;
  onEdit: (settings: EffectiveNamespace) => void;
}) {
  const { t } = useTranslation();
  const [showUnused, setShowUnused] = useState(false);
  const needle = filter.trim().toLowerCase();
  const matching = needle
    ? settings.filter((namespace) =>
        titleOf(namespace).toLowerCase().includes(needle),
      )
    : settings;
  // Settings the problem never reads (another problem type's evaluator)
  // come last, and only on demand or when a filter names them.
  const unused = matching.filter((namespace) => namespace.unusedByProblem);
  const used = matching.filter((namespace) => !namespace.unusedByProblem);
  const shown = showUnused || needle ? [...used, ...unused] : used;
  return (
    <>
      {settings.length >= FILTER_FROM && (
        <div className="relative max-w-xs">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            type="search"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            placeholder={t('admin.editor.filterSettings')}
            aria-label={t('admin.editor.filterSettings')}
            className="h-8 pl-8 text-sm"
          />
        </div>
      )}
      {matching.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t('admin.editor.noSettingsMatch', { query: filter.trim() })}
        </p>
      ) : shown.length === 0 ? null : (
        // One list of every config, grouped by config; a long one shows its
        // first configs and the rest on demand.
        <ShowMoreList items={shown} limit={5} resetKey={needle}>
          {(configs) => (
            <div className="divide-y overflow-hidden rounded-lg border">
              {configs.map((namespace) => (
                <NamespaceSettings
                  key={`${namespace.pluginId}/${namespace.namespace}`}
                  settings={namespace}
                  title={titleOf(namespace)}
                  onEdit={() => onEdit(namespace)}
                />
              ))}
            </div>
          )}
        </ShowMoreList>
      )}
      {!needle && unused.length > 0 && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="h-7 px-3 text-xs text-muted-foreground"
          aria-expanded={showUnused}
          onClick={() => setShowUnused(!showUnused)}
        >
          {showUnused
            ? t('admin.editor.hideOtherTypes')
            : t('admin.editor.showOtherTypes', { count: unused.length })}
        </Button>
      )}
    </>
  );
}

function NamespaceSettings({
  settings,
  title,
  onEdit,
}: {
  settings: EffectiveNamespace;
  title: string;
  onEdit: () => void;
}) {
  const { t, lookup } = useTranslation();
  return (
    <section aria-label={title}>
      <header className="flex items-center justify-between gap-2 bg-muted/40 px-4 py-2">
        <h3 className="text-sm font-medium">{title}</h3>
        <div className="flex items-center gap-2">
          {settings.unusedByProblem && (
            <Badge variant="outline">{t('admin.editor.otherTypes')}</Badge>
          )}
          {!settings.unavailable &&
            !settings.unresolved &&
            !settings.unusedByProblem &&
            settings.switched &&
            !settings.enabled && (
              <Badge variant="outline">{t('admin.editor.pluginOff')}</Badge>
            )}
          {!settings.unavailable && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="h-7"
              aria-label={t('admin.editor.editNamespace', { name: title })}
              onClick={onEdit}
            >
              <Pencil className="h-3.5 w-3.5" />
              {t('admin.edit')}
            </Button>
          )}
        </div>
      </header>
      {settings.unavailable ? (
        <p role="status" className="px-4 py-3 text-sm text-muted-foreground">
          {lookup(errorCodeKey(settings.unavailable), {
            plugin: pluginName(lookup, settings.pluginId),
          }) ?? t('config.loadFailed')}
        </p>
      ) : settings.unresolved ? (
        <p role="status" className="px-4 py-3 text-sm text-muted-foreground">
          {t('admin.editor.settingsUnresolved')}
        </p>
      ) : settings.fields.length === 0 ? (
        <p className="px-4 py-3 text-sm text-muted-foreground">
          {t('admin.editor.noFields')}
        </p>
      ) : (
        <ShowMoreList
          items={settings.fields}
          limit={8}
          buttonClassName="m-1 h-7 px-3 text-xs text-muted-foreground"
        >
          {(fields) => (
            <table className="w-full text-sm">
              <thead className="sr-only">
                <tr>
                  <th>{t('admin.editor.field')}</th>
                  <th>{t('admin.editor.value')}</th>
                  <th>{t('admin.editor.source')}</th>
                </tr>
              </thead>
              <tbody className="divide-y">
                {fields.map((field) => (
                  <FieldRow key={field.key} settings={settings} field={field} />
                ))}
              </tbody>
            </table>
          )}
        </ShowMoreList>
      )}
    </section>
  );
}

function FieldRow({
  settings,
  field,
}: {
  settings: EffectiveNamespace;
  field: EffectiveField;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const pluginText = usePluginText();
  const fieldName = useFieldName();
  const name = settings.schema
    ? fieldName(
        {
          pluginId: settings.pluginId,
          namespace: settings.namespace,
          schema: settings.schema,
        },
        field.key,
      )
    : field.key;
  const words = { yes: t('config.yes'), no: t('config.no') };
  const shown = (() => {
    if (field.withheld) return t('config.withheldValue');
    if (field.value === undefined || field.value === null) return '—';
    if (field.prop.writeOnly) return t('config.withheldValue');
    const index = field.prop.enum?.indexOf(field.value) ?? -1;
    if (index >= 0) {
      return pluginText(
        pluginKeys.configOption(
          settings.pluginId,
          settings.namespace,
          [field.key],
          String(field.value),
        ),
        field.prop['x-enum-titles']?.[index] ?? String(field.value),
      );
    }
    if (isTextFiles(field.prop)) {
      const files = textFiles(field.value);
      return files.length > 0
        ? format.list(files.map((file) => file.filename))
        : t('admin.editor.noFiles');
    }
    if (Array.isArray(field.value)) {
      return t('admin.editor.items', { count: field.value.length });
    }
    return valueText(field.value, words) ?? JSON.stringify(field.value);
  })();
  const unit =
    field.prop['x-unit'] &&
    pluginText(
      pluginKeys.configField(
        settings.pluginId,
        settings.namespace,
        [field.key],
        'unit',
      ),
      field.prop['x-unit'],
    );
  return (
    <tr>
      <th scope="row" className="w-2/5 px-4 py-2 text-left font-normal">
        {name}
      </th>
      <td className="px-4 py-2 font-mono text-xs break-all">
        <span className="line-clamp-3" title={shown}>
          {shown}
          {unit && typeof field.value === 'number' && !field.withheld
            ? ` ${unit}`
            : ''}
        </span>
      </td>
      <td className="w-1/4 px-4 py-2 text-right">
        <SourceBadge field={field} />
      </td>
    </tr>
  );
}

function SourceBadge({ field }: { field: EffectiveField }) {
  const { t } = useTranslation();
  const text =
    field.source === 'default'
      ? t('admin.editor.sourceDefault')
      : field.source === 'disabled'
        ? t('config.source.disabled')
        : configSourceName(field.source, t);
  return (
    <Badge
      variant={field.source === 'default' ? 'outline' : 'secondary'}
      className="font-normal"
    >
      {text}
    </Badge>
  );
}
