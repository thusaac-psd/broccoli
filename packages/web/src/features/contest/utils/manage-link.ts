/**
 * What the contest overview's `?manage=` opens: a dialog of the contest's
 * admin actions, so the sidebar, a plugin page or a list elsewhere links
 * straight to it.
 */
export type ContestManageTarget = 'settings' | 'participants' | 'seats';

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

/** The `?manage=` value a URL names, or null when it names none we know. */
export function parseManageTarget(
  value: string | null,
): ContestManageTarget | null {
  return value === 'settings' || value === 'participants' || value === 'seats'
    ? value
    : null;
}
