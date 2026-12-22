import type { PrintStation, StationPrinter, StationsResponse } from '../types';

/** A printer with the station that drives it. */
export interface BoardPrinter extends StationPrinter {
  station: string;
  online: boolean;
}

export type PrinterTone = 'stalled' | 'printing' | 'ready' | 'offline';

/** Every printer of `stations`, stalled ones first, then by name. */
export function boardPrinters(stations: PrintStation[]): BoardPrinter[] {
  return stations
    .flatMap((s) =>
      s.printers.map((p) => ({ ...p, station: s.name, online: s.online })),
    )
    .sort(
      (a, b) =>
        Number(b.stalled) - Number(a.stalled) ||
        a.name.localeCompare(b.name, undefined, { numeric: true }),
    );
}

/** How a printer reads at a glance. */
export function printerTone(p: BoardPrinter): PrinterTone {
  if (p.stalled) return 'stalled';
  if (!p.online) return 'offline';
  if (p.state === 'busy' || p.jobs_in_printer > 0) return 'printing';
  return 'ready';
}

/**
 * Each printer's share of the pages printed, from 0 to 1, by its place in
 * `printers`; all zero while nothing is printed.
 */
export function pageShares(printers: { pages_printed: number }[]): number[] {
  const most = Math.max(0, ...printers.map((p) => p.pages_printed));
  return printers.map((p) => (most === 0 ? 0 : p.pages_printed / most));
}

/** What stops the contest's prints until a person steps in, if anything. */
export function heldUp(
  stations: Pick<StationsResponse, 'data' | 'pending_jobs'>,
):
  | { kind: 'stalled'; printers: string[] }
  | { kind: 'noStation'; jobs: number }
  | null {
  const waiting = stations.pending_jobs > 0;
  const stalled = boardPrinters(stations.data).filter(
    (p) => p.stalled && (waiting || p.jobs_in_printer > 0),
  );
  if (stalled.length > 0) {
    return { kind: 'stalled', printers: stalled.map((p) => p.name) };
  }
  if (waiting && !stations.data.some((s) => s.online)) {
    return { kind: 'noStation', jobs: stations.pending_jobs };
  }
  return null;
}
