import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { PrintStation, StationPrinter } from '../types.ts';
import {
  boardPrinters,
  pageShares,
  printerChoices,
  printerTone,
  stalledPrinters,
  unservedJobs,
} from './printers.ts';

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
  empty_rooms: [],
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

test("a stalled printer matters while it holds the contest's jobs or some wait", () => {
  const desk = (printers: StationPrinter[], pending_jobs: number) =>
    stalledPrinters({ data: [station('desk', true, printers)], pending_jobs });
  const holding = printer('hp-2', { stalled: true, jobs_in_printer: 1 });
  assert.deepEqual(desk([holding], 0), ['hp-2']);
  const empty = printer('hp-2', { stalled: true });
  assert.deepEqual(desk([empty], 2), ['hp-2']);
  assert.deepEqual(desk([empty], 0), [], "another contest's jobs stalled it");
  assert.deepEqual(desk([printer('hp-1')], 2), []);
});

test('printers that share a name are told apart by their station', () => {
  const choices = printerChoices([
    station('hall', true, [printer('main'), printer('color')]),
    station('desk', false, [printer('main')]),
  ]);
  assert.deepEqual(
    choices.map((c) => [c.label, c.station, c.printer, c.working]),
    [
      ['color', 'hall', 'color', true],
      ['desk / main', 'desk', 'main', false],
      ['hall / main', 'hall', 'main', true],
    ],
  );
  assert.equal(new Set(choices.map((c) => c.key)).size, 3);
});

test('the jobs no station takes are counted across rooms', () => {
  assert.deepEqual(
    unservedJobs({
      unserved_jobs: [
        { room: 'Hall B', jobs: 3, job_ids: [1, 2, 3] },
        { room: null, jobs: 1, job_ids: [4] },
      ],
    }),
    { jobs: 4, rooms: ['Hall B', null] },
  );
});
