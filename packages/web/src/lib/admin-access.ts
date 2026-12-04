import {
  CONTEST_MANAGE,
  PLUGIN_MANAGE,
  PROBLEM_CREATE,
  USER_MANAGE,
} from '@broccoli/web-sdk/permissions';

/**
 * Who sees the admin overview: the sidebar's Dashboard link and the page
 * itself read this one list, so a viewer never reaches a page the sidebar
 * would not show them.
 */
export const DASHBOARD_PERMISSIONS = [
  USER_MANAGE,
  PROBLEM_CREATE,
  CONTEST_MANAGE,
  PLUGIN_MANAGE,
] as const;

export function canSeeDashboard(permissions: readonly string[]): boolean {
  return DASHBOARD_PERMISSIONS.some((perm) => permissions.includes(perm));
}
