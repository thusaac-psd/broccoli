import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Block, Slate } from '../model.ts';
import * as history from './history.ts';
import {
  add,
  align,
  BLOCKS_MAX,
  distribute,
  duplicate,
  moveTo,
  nudge,
  remove,
  restack,
} from './ops.ts';
import { measure, snapMove, snapResize } from './snap.ts';

const box = (x: number, y: number, w: number, h: number) => ({ x, y, w, h });

test('a block near the canvas centre snaps onto it, with its guide', () => {
  const snapped = snapMove(box(955, 503, 200, 100), []);
  // The centre (955 + 100 = 1055) is 95 off; the left edge is 5 off 960.
  assert.equal(snapped.rect.x, 960);
  assert.ok(
    snapped.guides.some((g) => g.axis === 'x' && g.at === 960),
    'the centre line',
  );
});

test("a block snaps to another's edge, and falls to the grid when nothing is near", () => {
  const other = box(400, 300, 300, 200);
  // The dragged block's left edge 4 px off the other's right edge.
  const snapped = snapMove(box(704, 611, 100, 50), [other]);
  assert.equal(snapped.rect.x, 700);
  // Nothing within the threshold vertically: the y falls to the grid.
  assert.equal(snapped.rect.y, 608);
  assert.ok(snapped.guides.every((g) => g.axis === 'x'));
});

test('a block between two neighbours centres in the gap, with both gaps shown', () => {
  const left = box(100, 400, 200, 100);
  const right = box(900, 400, 200, 100);
  // Room 600 - 100 = 500: equal gaps of 250 put the block at 550.
  const snapped = snapMove(box(546, 420, 100, 60), [left, right]);
  assert.equal(snapped.rect.x, 550);
  const spacing = snapped.guides.filter((g) => g.kind === 'spacing');
  assert.equal(spacing.length, 2);
  assert.ok(spacing.every((g) => g.gap === 250));
});

test('Alt places a block exactly, still kept on the canvas', () => {
  assert.deepEqual(
    snapMove(box(955, 503, 200, 100), [], { free: true }).rect,
    box(955, 503, 200, 100),
  );
  assert.deepEqual(
    snapMove(box(1850, -20, 200, 100), [], { free: true }).rect,
    box(1720, 0, 200, 100),
  );
});

test('the gaps to the nearest neighbours are measured on each side', () => {
  const m = measure(box(500, 500, 100, 100), [box(100, 520, 200, 40)]);
  assert.deepEqual(
    m.find((g) => g.axis === 'x' && g.to === 500),
    { axis: 'x', from: 300, to: 500, across: 550 },
  );
  // Nothing to the right: the gap runs to the canvas edge.
  assert.ok(m.some((g) => g.axis === 'x' && g.from === 600 && g.to === 1920));
});

test('resizing snaps only the edge that moves, and Shift keeps the shape', () => {
  const start = box(200, 200, 400, 200);
  // The right edge dragged to 957: 3 px off the centre line.
  const r = snapResize(start, { x: 'end', y: null }, 357, 0, []);
  assert.deepEqual(r.rect, box(200, 200, 760, 200));
  const left = snapResize(start, { x: 'start', y: null }, -105, 0, []);
  // 95 is 1 px off the safe line at 96.
  assert.deepEqual(left.rect, box(96, 200, 504, 200));
  const kept = snapResize(start, { x: 'end', y: 'end' }, 200, 10, [], {
    free: true,
    keepRatio: true,
  });
  assert.equal(kept.rect.w / kept.rect.h, 2);
  // Never below the smallest side.
  assert.equal(snapResize(start, { x: 'end', y: null }, -500, 0, []).rect.w, 8);
});

test('a drag is one step of history, and undo and redo walk the steps', () => {
  let h = history.start(1);
  h = history.preview(h, 2);
  h = history.preview(h, 3);
  h = history.commit(h, 4);
  assert.deepEqual(h.past, [1]);
  h = history.commit(h, 5);
  h = history.undo(h);
  assert.equal(h.present, 4);
  h = history.undo(h);
  assert.equal(h.present, 1);
  h = history.undo(h);
  assert.equal(h.present, 1);
  h = history.redo(h);
  assert.equal(h.present, 4);
  // A new change drops what redo had.
  h = history.commit(h, 9);
  assert.deepEqual(h.future, []);
  // A change to the same value is no step.
  const before = h.past.length;
  h = history.commit(h, 9);
  assert.equal(h.past.length, before);
  // Escape puts a gesture back.
  h = history.cancel(history.preview(h, 10));
  assert.equal(h.present, 9);
});

test('history keeps a bounded number of steps', () => {
  let h = history.start(0);
  for (let i = 1; i <= history.HISTORY_MAX + 20; i++) h = history.commit(h, i);
  assert.equal(h.past.length, history.HISTORY_MAX);
});

const text = (id: string, x: number, y: number, w = 100, h = 50): Block => ({
  id,
  kind: 'text',
  x,
  y,
  w,
  h,
  props: {
    text: id,
    role: 'body',
    align: 'start',
    weight: 'regular',
    colour: 'paper',
  },
});

const slate = (...blocks: Block[]): Slate => ({
  theme: 'default',
  background: { source: 'theme', fit: 'cover' },
  blocks,
});

test('nudging moves unlocked blocks only, kept on the canvas', () => {
  const s = slate(text('a', 0, 0), { ...text('b', 10, 10), locked: true });
  const moved = nudge(s, new Set(['a', 'b']), -10, 5);
  assert.deepEqual([moved.blocks[0]!.x, moved.blocks[0]!.y], [0, 5]);
  assert.deepEqual([moved.blocks[1]!.x, moved.blocks[1]!.y], [10, 10]);
});

test('a duplicate gets a fresh id, offset, shown and unlocked; a slate stops at its limit', () => {
  const s = slate({ ...text('text-1', 100, 100), locked: true, hidden: true });
  const { slate: next, added } = duplicate(s, new Set(['text-1']));
  assert.deepEqual(added, ['text-2']);
  const copy = next.blocks[1]!;
  assert.deepEqual(
    [copy.x, copy.y, copy.locked, copy.hidden],
    [116, 116, false, false],
  );
  const full = slate(
    ...Array.from({ length: BLOCKS_MAX }, (_, i) => text(`t${i}`, 0, 0)),
  );
  assert.equal(add(full, text('x', 0, 0)).blocks.length, BLOCKS_MAX);
  assert.equal(duplicate(full, new Set(['t0'])).added.length, 0);
});

test('align lines up with the group, or the canvas for one block', () => {
  const s = slate(text('a', 100, 100, 100), text('b', 300, 200, 50));
  const right = align(s, new Set(['a', 'b']), 'right');
  assert.deepEqual(
    right.blocks.map((b) => b.x + b.w),
    [350, 350],
  );
  const centred = align(s, new Set(['a']), 'hcenter');
  assert.equal(centred.blocks[0]!.x, 910);
});

test('distribute spaces three blocks evenly between the outer two', () => {
  const s = slate(
    text('a', 0, 0, 100),
    text('b', 150, 0, 100),
    text('c', 900, 0, 100),
  );
  const d = distribute(s, new Set(['a', 'b', 'c']), 'x');
  assert.deepEqual(
    d.blocks.map((b) => b.x),
    [0, 450, 900],
  );
  // Two are not distributed.
  assert.equal(distribute(s, new Set(['a', 'b']), 'x'), s);
});

test('restack moves a block in the drawing order; delete keeps locked blocks', () => {
  const s = slate(text('a', 0, 0), text('b', 0, 0), {
    ...text('c', 0, 0),
    locked: true,
  });
  assert.deepEqual(
    restack(s, 'a', 1).blocks.map((b) => b.id),
    ['b', 'a', 'c'],
  );
  assert.equal(restack(s, 'c', 1), s);
  assert.deepEqual(
    remove(s, new Set(['a', 'c'])).blocks.map((b) => b.id),
    ['b', 'c'],
  );
});

test('moveTo puts a block anywhere in the drawing order', () => {
  const s = slate(text('a', 0, 0), text('b', 0, 0), text('c', 0, 0));
  const ids = (next: typeof s) => next.blocks.map((b) => b.id);
  assert.deepEqual(ids(moveTo(s, 'a', 2)), ['b', 'c', 'a']);
  assert.deepEqual(ids(moveTo(s, 'c', 0)), ['c', 'a', 'b']);
  assert.deepEqual(ids(moveTo(s, 'b', 9)), ['a', 'c', 'b']);
  assert.equal(moveTo(s, 'b', 1), s);
  assert.equal(moveTo(s, 'x', 0), s);
});
