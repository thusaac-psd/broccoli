import type { ApiClient } from '@broccoli/web-sdk/api';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Label,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from '@broccoli/web-sdk/ui';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useId } from 'react';

import {
  CONFIG_CASCADE_QUERY_KEY,
  enablementQueryKey,
  fetchEnablement,
  putEnablement,
} from './queries';
import type { ConfigScope } from './types';

type Choice = boolean | null;

/**
 * Whether a plugin runs everywhere, or at a problem, contest or problem in a
 * contest: the scope's own record, apart from the plugin's settings, so it
 * applies to all of them at once and takes effect as soon as it is picked.
 * Plugin-wide there is no level above, so no record and an off one both
 * leave the plugin off unless a problem or contest switches it on: the
 * switch offers on and off, and off removes the record.
 */
export function PluginEnablementToggle({
  apiClient,
  scope,
  pluginId,
  invalidateKeys,
}: {
  apiClient: ApiClient;
  scope: ConfigScope;
  pluginId: string;
  invalidateKeys: string[][];
}) {
  const { t } = useTranslation();
  const labelId = useId();
  const hintId = useId();
  const controlId = useId();
  const queryClient = useQueryClient();
  const key = enablementQueryKey(scope, pluginId);
  const state = useQueryState(
    useQuery({
      queryKey: key,
      queryFn: () => fetchEnablement(apiClient, scope, pluginId),
    }),
  );
  const change = useMutation({
    mutationFn: (enabled: Choice) =>
      putEnablement(apiClient, scope, pluginId, enabled),
    onSuccess: (_, enabled) => {
      queryClient.setQueryData(key, enabled);
      queryClient.invalidateQueries({ queryKey: CONFIG_CASCADE_QUERY_KEY });
      for (const invalidate of invalidateKeys) {
        queryClient.invalidateQueries({ queryKey: invalidate });
      }
    },
  });

  const current: Choice | undefined =
    state.status === 'data' || state.status === 'empty'
      ? state.data
      : undefined;
  const pluginWide = scope.scope === 'plugin';
  const picked = change.isPending ? change.variables : current;
  // Plugin-wide, an off record reads as no record: both leave it off.
  const shown = pluginWide && picked === false ? null : picked;
  const options: { value: Choice; label: string }[] = pluginWide
    ? [
        { value: null, label: t('plugins.config.disabledLabel') },
        { value: true, label: t('plugins.config.enabledLabel') },
      ]
    : [
        { value: null, label: t('plugins.config.inherit') },
        { value: true, label: t('plugins.config.enabledLabel') },
        { value: false, label: t('plugins.config.disabledLabel') },
      ];
  const hint =
    shown === undefined
      ? null
      : pluginWide
        ? shown
          ? t('plugins.config.everywhereHint')
          : t('plugins.config.nowhereHint')
        : shown === null
          ? t('plugins.config.inheritHint')
          : shown
            ? t('plugins.config.enabledHint')
            : t('plugins.config.disabledHint');

  const status =
    state.status === 'error' ? (
      <p id={hintId} role="alert" className="text-xs text-destructive">
        {t('plugins.config.statusLoadFailed')}
      </p>
    ) : change.isError ? (
      <p id={hintId} role="alert" className="text-xs text-destructive">
        {t('plugins.config.statusSaveFailed')}
      </p>
    ) : (
      <p
        id={hintId}
        className="text-xs text-muted-foreground"
        aria-live="polite"
      >
        {change.isPending ? t('plugins.config.statusSaving') : hint}
      </p>
    );
  const disabled = current === undefined || change.isPending;

  return (
    <div className="flex items-start justify-between gap-4 border-b pb-4">
      <div className="grid min-w-0 gap-1">
        <Label id={labelId} htmlFor={controlId} className="leading-5">
          {pluginWide
            ? t('plugins.config.pluginWideStatus')
            : t('plugins.config.pluginStatus')}
        </Label>
        {status}
      </div>
      {pluginWide ? (
        <div className="flex h-5 shrink-0 items-center">
          <Switch
            id={controlId}
            aria-describedby={hintId}
            checked={shown === true}
            disabled={disabled}
            onCheckedChange={(on) => change.mutate(on ? true : null)}
          />
        </div>
      ) : (
        <Select
          value={shown === undefined ? undefined : String(shown)}
          disabled={disabled}
          onValueChange={(v) => {
            const next = options.find((o) => String(o.value) === v)?.value;
            if (next !== undefined && next !== shown) change.mutate(next);
          }}
        >
          <SelectTrigger
            id={controlId}
            aria-describedby={hintId}
            className="w-40 shrink-0"
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent align="end">
            {options.map((option) => (
              <SelectItem
                key={String(option.value)}
                value={String(option.value)}
              >
                {option.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </div>
  );
}
