/** Which plugins the plugin list shows. */
export const PLUGIN_STATUSES = [
  'all',
  'enabled',
  'disabled',
  'attention',
] as const;
export type PluginStatusFilter = (typeof PLUGIN_STATUSES)[number];

export function pluginStatusOf(value: string | null): PluginStatusFilter {
  return PLUGIN_STATUSES.find((s) => s === value) ?? 'all';
}

interface FilterablePlugin {
  id: string;
  enabled: boolean;
  fleet: { state: string };
}

/**
 * The plugins matching `search` (in their shown name or their id, any case)
 * and `status`: enabled, disabled, or needing attention (failing, or not yet
 * applied on every server).
 */
export function filterPlugins<P extends FilterablePlugin>(
  plugins: readonly P[],
  search: string,
  status: PluginStatusFilter,
  nameOf: (plugin: P) => string,
): P[] {
  const text = search.trim().toLowerCase();
  return plugins.filter((plugin) => {
    if (
      text &&
      !plugin.id.toLowerCase().includes(text) &&
      !nameOf(plugin).toLowerCase().includes(text)
    ) {
      return false;
    }
    switch (status) {
      case 'enabled':
        return plugin.enabled;
      case 'disabled':
        return !plugin.enabled;
      case 'attention':
        return (
          plugin.fleet.state === 'failed' || plugin.fleet.state === 'pending'
        );
      case 'all':
        return true;
    }
  });
}
