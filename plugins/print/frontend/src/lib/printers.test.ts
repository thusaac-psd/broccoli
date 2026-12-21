import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { PrintStation, StationPrinter } from '../types.ts';
import { boardPrinters, heldUp, pageShares, printerTone } from './printers.ts';

const printer = (name: string, over: Partial<StationPrinter> = {}) => ({
  name,
  state: 'ready' as const,
  reason: null,
  os_queue: 0,
  pages_printed: 0,
  jobs_done: 0,
  jobs_in_printer: 0,
  last_printed_at: null,
  stalled: false,
  stalled_since: null,
  ...over,
});

const station = (
  name: string,
  online: boolean,
  printers: StationPrinter[],
): PrintStation => ({
  name,
  online,
  version: null,
  last_seen: null,
  rooms: [],
  printers,
});

test('stalled printers lead the board, the rest go by name in natural order', () => {
  const board = boardPrinters([
    station('desk', true, [printer('hp-10'), printer('hp-2')]),
    station('hall', true, [printer('hp-3', { stalled: true })]),
  ]);
  assert.deepEqual(
    board.map((p) => [p.name, p.station]),
    [
      ['hp-3', 'hall'],
      ['hp-2', 'desk'],
      ['hp-10', 'desk'],
    ],
  );
});

test('a printer reads stalled before anything else, then offline, printing, ready', () => {
  const [a, b, c, d] = boardPrinters([
    station('desk', true, [
      printer('a', { state: 'busy' }),
      printer('b', { jobs_in_printer: 1 }),
      printer('c'),
    ]),
    station('hall', false, [printer('d')]),
  ]);
  assert.deepEqual([a, b, c, d].map(printerTone), [
    'printing',
    'printing',
    'ready',
    'offline',
  ]);
  assert.equal(printerTone({ ...d, stalled: true }), 'stalled');
});

test('page shares compare each printer with the one that printed most', () => {
  assert.deepEqual(
    pageShares([{ pages_printed: 50 }, { pages_printed: 100 }]),
    [0.5, 1],
  );
  assert.deepEqual(pageShares([{ pages_printed: 0 }]), [0]);
  assert.deepEqual(pageShares([]), []);
});

test('prints are held up by a printer stalled with them or no station to take them', () => {
  const stalled = printer('hp-2', { stalled: true, jobs_in_printer: 1 });
  const desk = (online: boolean, ...printers: StationPrinter[]) => ({
    data: [station('desk', online, printers)],
  });
  assert.deepEqual(heldUp({ ...desk(true, stalled), pending_jobs: 0 }), {
    kind: 'stalled',
    printers: ['hp-2'],
  });
  assert.deepEqual(
    heldUp({ ...desk(false, printer('hp-1')), pending_jobs: 2 }),
    {
      kind: 'noStation',
      jobs: 2,
    },
  );
  assert.equal(
    heldUp({ ...desk(true, printer('hp-1')), pending_jobs: 2 }),
    null,
    'a queue that moves needs nobody',
  );
  assert.equal(
    heldUp({
      ...desk(true, printer('hp-2', { stalled: true })),
      pending_jobs: 0,
    }),
    null,
    "another contest's jobs stalled it",
  );
});
