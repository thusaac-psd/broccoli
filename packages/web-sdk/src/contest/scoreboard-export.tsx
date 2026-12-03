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
}

/**
 * How the page exports the mounted scoreboard: the whole board, which a
 * board the server pages fetches only when asked.
 */
export interface ScoreboardExport {
  /** The whole board as a table. */
  table: () => Promise<ScoreboardTable>;
  /**
   * The export button's label when the default would mislead, for example
   * on a staff view that shows more than the board its viewers share.
   */
  label?: string;
}

// The table the mounted scoreboard publishes. A module-level store, not a
// React context, so a board reaches the page whatever tree the slot that
// renders it sits in.
let current: ScoreboardExport | null = null;
const listeners = new Set<() => void>();

function publish(exporter: ScoreboardExport | null): void {
  if (current === exporter) return;
  current = exporter;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function snapshot(): ScoreboardExport | null {
  return current;
}

/**
 * Publishes how to export a scoreboard for the page, or `null` while there
 * is nothing to export (still loading, or an empty board). Pass a memoised
 * value: a new one each render publishes again. Unmounting the board
 * withdraws it.
 */
export function useScoreboardExport(exporter: ScoreboardExport | null): void {
  useEffect(() => {
    publish(exporter);
  }, [exporter]);
  useEffect(
    () => () => {
      publish(null);
    },
    [],
  );
}

/**
 * How to export the mounted scoreboard, as it publishes with
 * `useScoreboardExport`, or `null` when no board publishes one.
 */
export function useScoreboardExporter(): ScoreboardExport | null {
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}
