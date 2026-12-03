import type { ApiClient } from '@broccoli/web-sdk/api';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Label } from '@broccoli/web-sdk/ui';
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

  return (
    <div className="rounded-lg border p-3 space-y-2">
      <Label id={labelId} className="text-sm font-medium">
        {pluginWide
          ? t('plugins.config.pluginWideStatus')
          : t('plugins.config.pluginStatus')}
      </Label>
      <div
        role="radiogroup"
        aria-labelledby={labelId}
        aria-describedby={hintId}
        aria-busy={change.isPending || state.status === 'loading'}
        className={`grid ${pluginWide ? 'grid-cols-2' : 'grid-cols-3'} rounded-lg border border-border overflow-hidden bg-muted text-center divide-x divide-border`}
      >
        {options.map((option) => {
          const checked = shown === option.value;
          return (
            <button
              key={String(option.value)}
              type="button"
              role="radio"
              aria-checked={checked}
              disabled={current === undefined || change.isPending}
              onClick={() => {
                if (option.value !== shown) change.mutate(option.value);
              }}
              className={`py-2 px-2 text-xs border-none transition-all duration-150 cursor-pointer disabled:cursor-default ${
                checked
                  ? 'bg-card font-semibold opacity-100'
                  : 'bg-transparent opacity-60 hover:opacity-80'
              }`}
            >
              {option.label}
            </button>
          );
        })}
      </div>
      {state.status === 'error' ? (
        <p
          id={hintId}
          role="alert"
          className="text-[11px] text-destructive m-0"
        >
          {t('plugins.config.statusLoadFailed')}
        </p>
      ) : change.isError ? (
        <p
          id={hintId}
          role="alert"
          className="text-[11px] text-destructive m-0"
        >
          {t('plugins.config.statusSaveFailed')}
        </p>
      ) : (
        <p
          id={hintId}
          className="text-[11px] text-muted-foreground m-0"
          aria-live="polite"
        >
          {change.isPending ? t('plugins.config.statusSaving') : hint}
        </p>
      )}
    </div>
  );
}
