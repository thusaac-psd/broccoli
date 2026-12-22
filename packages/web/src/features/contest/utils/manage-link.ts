/**
 * What the contest overview's `?manage=` opens: a dialog of the contest's
 * admin actions, so the sidebar, the search, a plugin page or a list
 * elsewhere links straight to it.
 */
const TARGETS = [
  'settings',
  'participants',
  'seats',
  'problems',
  'warm',
  'copy',
] as const;
export type ContestManageTarget = (typeof TARGETS)[number];

export function contestManagePath(
  contestId: number,
  target: ContestManageTarget,
): string {
  return `/contests/${contestId}?manage=${target}`;
}

/** The contest's settings: its details and every feature's contest settings. */
export function contestSettingsPath(contestId: number): string {
  return contestManagePath(contestId, 'settings');
}

/** The contest's settings, opened on one plugin's namespace. */
export function contestPluginSettingsPath(
  contestId: number,
  pluginId: string,
  namespace: string,
): string {
  const at = new URLSearchParams({ plugin: pluginId, namespace });
  return `${contestSettingsPath(contestId)}&${at}`;
}

/** The `?manage=` value a URL names, or null when it names none we know. */
export function parseManageTarget(
  value: string | null,
): ContestManageTarget | null {
  return TARGETS.find((target) => target === value) ?? null;
}
