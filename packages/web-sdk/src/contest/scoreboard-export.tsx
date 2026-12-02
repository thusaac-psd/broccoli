import { useEffect, useSyncExternalStore } from 'react';

/** One cell of a scoreboard's export table: text, a number, or empty. */
export type ScoreboardCell = string | number | null;

/**
 * A scoreboard as data: its column names and one row per entry, each cell
 * a real value (a username and a display name apart, a score or a penalty
 * as a number), not as the board draws it.
 */
export interface ScoreboardTable {
  columns: string[];
  rows: ScoreboardCell[][];
  /**
   * The export button's label when the default would mislead, for example
   * on a staff view that shows more than the board its viewers share.
   */
  label?: string;
}

// The table the mounted scoreboard publishes. A module-level store, not a
// React context, so a board reaches the page whatever tree the slot that
// renders it sits in.
let current: ScoreboardTable | null = null;
const listeners = new Set<() => void>();

function publish(table: ScoreboardTable | null): void {
  if (current === table) return;
  current = table;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function snapshot(): ScoreboardTable | null {
  return current;
}

/**
 * Publishes a scoreboard's table for the page to export, or `null` while
 * there is none (still loading). Pass a memoised table: a new one each
 * render publishes again. Unmounting the board withdraws its table.
 */
export function useScoreboardExport(table: ScoreboardTable | null): void {
  useEffect(() => {
    publish(table);
  }, [table]);
  useEffect(
    () => () => {
      publish(null);
    },
    [],
  );
}

/**
 * The table the mounted scoreboard publishes with `useScoreboardExport`, or
 * `null` when no board publishes one.
 */
export function useScoreboardExportTable(): ScoreboardTable | null {
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}
