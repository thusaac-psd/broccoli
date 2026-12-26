import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useState } from 'react';

/**
 * The thread a wide screen opens when the reader picked none: the first of
 * `items`, and then the same one while it stays listed, so a newer thread
 * taking the top never swaps the pane under someone reading or writing in
 * it. A new `listKey` (another view, filter or search) starts at the top.
 */
export function useDefaultThread(
  items: readonly Clarification[],
  listKey: string,
): number | null {
  const [held, setHeld] = useState<{ key: string; id: number | null }>({
    key: listKey,
    id: null,
  });
  const id =
    held.key === listKey && items.some((c) => c.id === held.id)
      ? held.id
      : (items[0]?.id ?? null);
  if (held.key !== listKey || held.id !== id) setHeld({ key: listKey, id });
  return id;
}
