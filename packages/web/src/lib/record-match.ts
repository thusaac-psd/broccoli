import type { RecordOption } from '@broccoli/web-sdk/ui';

function numberOf(search: string): number | null {
  const text = search.trim().replace(/^#/, '');
  return /^\d+$/.test(text) ? Number(text) : null;
}

/** A contest's problems matching `search` by label, title or id. */
export function matchContestProblems<P extends RecordOption>(
  problems: P[],
  search: string,
): P[] {
  const text = search.trim().toLowerCase();
  if (!text) return problems;
  const id = numberOf(text);
  return problems.filter(
    (p) =>
      p.detail?.toLowerCase() === text ||
      p.label.toLowerCase().includes(text) ||
      (id !== null && p.value === id),
  );
}

/** Users matching `search` by username, display name or id. */
export function matchUsers<
  U extends { id: number; username: string; display_name: string },
>(users: U[], search: string): U[] {
  const text = search.trim().toLowerCase();
  if (!text) return users;
  const id = numberOf(text);
  return users.filter(
    (u) =>
      u.username.toLowerCase().includes(text) ||
      u.display_name.toLowerCase().includes(text) ||
      (id !== null && u.id === id),
  );
}
