import type {
  PrinterRef,
  PrintStation,
  StationPrinter,
  StationsResponse,
} from '../types';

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

/** A printer staff can pick, named so that no two read alike. */
export interface PrinterChoice extends PrinterRef {
  /** Unlike the label, unique and usable as a control's value. */
  key: string;
  label: string;
  /** Whether it takes jobs now: its station is online and it is not in error. */
  working: boolean;
}

export function printerKey({ station, printer }: PrinterRef): string {
  return JSON.stringify([station, printer]);
}

/**
 * Every printer of `stations` by name, with its station's name where two
 * stations have a printer of that name.
 */
export function printerChoices(stations: PrintStation[]): PrinterChoice[] {
  const printers = stations.flatMap((s) =>
    s.printers.map((p) => ({
      station: s.name,
      printer: p.name,
      working: s.online && p.state !== 'error',
    })),
  );
  return printers
    .map((p) => ({
      ...p,
      key: printerKey(p),
      label: printers.some(
        (o) => o.printer === p.printer && o.station !== p.station,
      )
        ? `${p.station} / ${p.printer}`
        : p.printer,
    }))
    .sort((a, b) =>
      a.label.localeCompare(b.label, undefined, { numeric: true }),
    );
}

/** The printers stalled with the contest's jobs, or while its jobs wait. */
export function stalledPrinters(
  stations: Pick<StationsResponse, 'data' | 'pending_jobs'>,
): string[] {
  const labels = new Map(
    printerChoices(stations.data).map((c) => [c.key, c.label]),
  );
  return boardPrinters(stations.data)
    .filter(
      (p) => p.stalled && (stations.pending_jobs > 0 || p.jobs_in_printer > 0),
    )
    .map((p) => {
      const ref = { station: p.station, printer: p.name };
      return labels.get(printerKey(ref)) ?? p.name;
    });
}

/** The waiting jobs no station takes: how many, and from which rooms. */
export function unservedJobs(
  stations: Pick<StationsResponse, 'unserved_jobs'>,
): {
  jobs: number;
  rooms: (string | null)[];
} {
  return {
    jobs: stations.unserved_jobs.reduce((sum, r) => sum + r.jobs, 0),
    rooms: stations.unserved_jobs.map((r) => r.room),
  };
}
