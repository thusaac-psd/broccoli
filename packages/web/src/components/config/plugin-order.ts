import type { ConfigEntry } from './queries';

/** What the ordering reads of an entry. */
type Entry = Pick<ConfigEntry, 'plugin_id' | 'updated_at' | 'unavailable'>;

/** A contest type and the plugin that provides it. */
export interface TypeProvider {
  contest_type: string;
  plugin_id: string;
}

/**
 * The plugins whose settings a contest of `contestType` lists, in order: the
 * one that provides its type first, then the rest by the name they show
 * under. A plugin that provides only other contest types is left out, since
 * nothing reads its settings here, unless some are saved or it cannot say.
 */
export function contestPluginOrder(
  entries: readonly Entry[],
  providers: readonly TypeProvider[],
  contestType: string | null | undefined,
  nameOf: (pluginId: string) => string,
  compare: (a: string, b: string) => number,
): string[] {
  const owns = (id: string) =>
    providers.some((p) => p.plugin_id === id && p.contest_type === contestType);
  const ofOtherType = (id: string) =>
    !!contestType && !owns(id) && providers.some((p) => p.plugin_id === id);
  const kept = new Set<string>();
  for (const entry of entries) {
    const saved = entry.updated_at != null || entry.unavailable != null;
    if (saved || !ofOtherType(entry.plugin_id)) kept.add(entry.plugin_id);
  }
  return [...kept].sort(
    (a, b) =>
      Number(owns(b)) - Number(owns(a)) || compare(nameOf(a), nameOf(b)),
  );
}
