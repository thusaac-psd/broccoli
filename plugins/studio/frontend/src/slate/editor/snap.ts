// Snapping for the slate editor: where a dragged or resized block lands,
// and the guides that say why. Pure, so the candidates, the threshold and
// equal spacing are tested apart from the pointer.

import { LIMITS } from '../../contract.gen.ts';
import { CANVAS } from '../model.ts';

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** The frame's safe area: nothing that must be read sits outside it. */
export const SAFE = { x: 96, y: 54 } as const;
/** The grid a block falls to when nothing nearer snaps it. */
export const GRID = 8;
/** How near, in canvas pixels, a line must be to pull a block onto it. */
export const THRESHOLD = 8;

/** A line the dragged block lines up with, drawn while it is held. */
export interface Guide {
  axis: 'x' | 'y';
  /** Where the line is: an x for a vertical line, a y for a horizontal. */
  at: number;
  /** The span it is drawn over, along the other axis. */
  from: number;
  to: number;
  /** `align`: an edge or centre lines up; `spacing`: the gaps either side
      are equal, and `gap` says how wide. */
  kind: 'align' | 'spacing';
  gap?: number;
}

/** A distance from the block to its nearest neighbour on one side. */
export interface Measure {
  axis: 'x' | 'y';
  /** The gap's two ends along `axis`, and where across it is drawn. */
  from: number;
  to: number;
  across: number;
}

export interface Snapped {
  rect: Rect;
  guides: Guide[];
  measures: Measure[];
}

type Edge = 'start' | 'center' | 'end';

interface Line {
  at: number;
  /** The span of what the line belongs to, for drawing the guide. */
  from: number;
  to: number;
}

/** The lines on one axis a block's edges and centre may snap to. */
function lines(axis: 'x' | 'y', others: Rect[]): Line[] {
  const size = axis === 'x' ? CANVAS.w : CANVAS.h;
  const across = axis === 'x' ? CANVAS.h : CANVAS.w;
  const safe = axis === 'x' ? SAFE.x : SAFE.y;
  const out: Line[] = [0, size / 2, size, safe, size - safe].map((at) => ({
    at,
    from: 0,
    to: across,
  }));
  for (const o of others) {
    const [start, len, aStart, aLen] =
      axis === 'x' ? [o.x, o.w, o.y, o.h] : [o.y, o.h, o.x, o.w];
    for (const at of [start, start + len / 2, start + len]) {
      out.push({ at, from: aStart, to: aStart + aLen });
    }
  }
  return out;
}

const startOf = (r: Rect, axis: 'x' | 'y') => (axis === 'x' ? r.x : r.y);
const lenOf = (r: Rect, axis: 'x' | 'y') => (axis === 'x' ? r.w : r.h);
const crossStart = (r: Rect, axis: 'x' | 'y') => (axis === 'x' ? r.y : r.x);
const crossLen = (r: Rect, axis: 'x' | 'y') => (axis === 'x' ? r.h : r.w);

/** Whether two rects overlap across `axis`: they sit in one row (x) or
    one column (y). */
const sameBand = (a: Rect, b: Rect, axis: 'x' | 'y') =>
  crossStart(a, axis) < crossStart(b, axis) + crossLen(b, axis) &&
  crossStart(b, axis) < crossStart(a, axis) + crossLen(a, axis);

interface AxisSnap {
  start: number;
  guides: Guide[];
}

/**
 * Where a block of `len` starting at `start` lands on `axis`, given the
 * edges in `moving` (the edges that move: all three when dragging, one
 * when resizing).
 */
function snapAxis(
  axis: 'x' | 'y',
  rect: Rect,
  others: Rect[],
  moving: Edge[],
  threshold: number,
): AxisSnap {
  const start = startOf(rect, axis);
  const len = lenOf(rect, axis);
  const offsets: Record<Edge, number> = {
    start: 0,
    center: len / 2,
    end: len,
  };
  let best: { delta: number; guides: Guide[] } | null = null;
  const consider = (delta: number, guides: Guide[]) => {
    if (Math.abs(delta) > threshold) return;
    if (!best || Math.abs(delta) < Math.abs(best.delta) - 0.01) {
      best = { delta, guides };
    } else if (Math.abs(Math.abs(delta) - Math.abs(best.delta)) <= 0.01) {
      best.guides.push(...guides);
    }
  };
  const cs = crossStart(rect, axis);
  const ce = cs + crossLen(rect, axis);
  for (const line of lines(axis, others)) {
    for (const edge of moving) {
      const delta = line.at - (start + offsets[edge]);
      consider(delta, [
        {
          axis,
          at: line.at,
          from: Math.min(line.from, cs),
          to: Math.max(line.to, ce),
          kind: 'align',
        },
      ]);
    }
  }
  // Equal spacing: the block centred between its neighbours either side
  // in its row (or column). Only a block that moves whole has this.
  if (moving.length === 3) {
    const band = others.filter((o) => sameBand(o, rect, axis));
    for (const a of band) {
      for (const b of band) {
        const aEnd = startOf(a, axis) + lenOf(a, axis);
        const bStart = startOf(b, axis);
        if (aEnd >= bStart) continue;
        const room = bStart - aEnd - len;
        if (room < 0) continue;
        const gap = room / 2;
        const at = aEnd + gap;
        const mid = (cs + ce) / 2;
        consider(at - start, [
          { axis, at: aEnd, from: mid, to: mid, kind: 'spacing', gap },
          {
            axis,
            at: at + len,
            from: mid,
            to: mid,
            kind: 'spacing',
            gap,
          },
        ]);
      }
    }
  }
  if (best) {
    const chosen: { delta: number; guides: Guide[] } = best;
    return { start: start + chosen.delta, guides: chosen.guides };
  }
  return { start, guides: [] };
}

const onGrid = (value: number) => Math.round(value / GRID) * GRID;

/** Keeps `rect` whole on the canvas. */
export function clampToCanvas(rect: Rect): Rect {
  const w = Math.min(rect.w, CANVAS.w);
  const h = Math.min(rect.h, CANVAS.h);
  return {
    x: Math.min(Math.max(0, rect.x), CANVAS.w - w),
    y: Math.min(Math.max(0, rect.y), CANVAS.h - h),
    w,
    h,
  };
}

/** The gaps from `rect` to its nearest neighbour (or the canvas edge) on
    each side, for drawing while it is held. */
export function measure(rect: Rect, others: Rect[]): Measure[] {
  const out: Measure[] = [];
  for (const axis of ['x', 'y'] as const) {
    const start = startOf(rect, axis);
    const end = start + lenOf(rect, axis);
    const size = axis === 'x' ? CANVAS.w : CANVAS.h;
    const across = crossStart(rect, axis) + crossLen(rect, axis) / 2;
    let before = 0;
    let after: number = size;
    for (const o of others) {
      if (!sameBand(o, rect, axis)) continue;
      const oStart = startOf(o, axis);
      const oEnd = oStart + lenOf(o, axis);
      if (oEnd <= start) before = Math.max(before, oEnd);
      if (oStart >= end) after = Math.min(after, oStart);
    }
    if (start > before) out.push({ axis, from: before, to: start, across });
    if (after > end) out.push({ axis, from: end, to: after, across });
  }
  return out;
}

/**
 * Where a block dragged to `rect` lands: an edge or centre within the
 * threshold of a line (the canvas's edges, centre and safe area, another
 * block's edges and centres) snaps onto it, or the block centres between
 * two neighbours; failing that it falls to the 8 px grid. `free` (Alt
 * held) places it exactly where the pointer put it.
 */
export function snapMove(
  rect: Rect,
  others: Rect[],
  { free = false, threshold = THRESHOLD } = {},
): Snapped {
  if (free) {
    const placed = clampToCanvas(rect);
    return { rect: placed, guides: [], measures: measure(placed, others) };
  }
  const all: Edge[] = ['start', 'center', 'end'];
  const x = snapAxis('x', rect, others, all, threshold);
  const y = snapAxis('y', rect, others, all, threshold);
  const placed = clampToCanvas({
    x: x.guides.length ? x.start : onGrid(rect.x),
    y: y.guides.length ? y.start : onGrid(rect.y),
    w: rect.w,
    h: rect.h,
  });
  return {
    rect: placed,
    guides: [...x.guides, ...y.guides],
    measures: measure(placed, others),
  };
}

/** Which edges a resize handle moves. */
export interface Handle {
  x: 'start' | 'end' | null;
  y: 'start' | 'end' | null;
}

/** The smallest side a block may have, as the server checks. */
export const { SIDE_MIN } = LIMITS;

/**
 * `start` resized by dragging `handle` by (`dx`, `dy`): the edges it moves
 * snap as a dragged block's do. `keepRatio` (Shift) keeps the block's
 * shape, led by the larger change.
 */
export function snapResize(
  start: Rect,
  handle: Handle,
  dx: number,
  dy: number,
  others: Rect[],
  {
    free = false,
    keepRatio = false,
    threshold = THRESHOLD,
  }: { free?: boolean; keepRatio?: boolean; threshold?: number } = {},
): Snapped {
  let { x, y, w, h } = start;
  if (handle.x === 'start') {
    x = start.x + dx;
    w = start.w - dx;
  } else if (handle.x === 'end') {
    w = start.w + dx;
  }
  if (handle.y === 'start') {
    y = start.y + dy;
    h = start.h - dy;
  } else if (handle.y === 'end') {
    h = start.h + dy;
  }
  const guides: Guide[] = [];
  if (!free) {
    if (handle.x) {
      const edge = handle.x;
      const sx = snapAxis('x', { x, y, w, h }, others, [edge], threshold);
      if (sx.guides.length) {
        if (edge === 'start') {
          w += x - sx.start;
          x = sx.start;
        } else {
          // The end moved by as much as the snap shifted the block.
          w += sx.start - x;
        }
        guides.push(...sx.guides);
      } else if (edge === 'start') {
        const nx = onGrid(x);
        w += x - nx;
        x = nx;
      } else {
        w = onGrid(x + w) - x;
      }
    }
    if (handle.y) {
      const edge = handle.y;
      const sy = snapAxis('y', { x, y, w, h }, others, [edge], threshold);
      if (sy.guides.length) {
        if (edge === 'start') {
          h += y - sy.start;
          y = sy.start;
        } else {
          h += sy.start - y;
        }
        guides.push(...sy.guides);
      } else if (edge === 'start') {
        const ny = onGrid(y);
        h += y - ny;
        y = ny;
      } else {
        h = onGrid(y + h) - y;
      }
    }
  }
  if (keepRatio && handle.x && handle.y && start.w > 0 && start.h > 0) {
    const ratio = start.w / start.h;
    if (Math.abs(w - start.w) >= Math.abs(h - start.h) * ratio) {
      const nh = Math.round(w / ratio);
      if (handle.y === 'start') y += h - nh;
      h = nh;
    } else {
      const nw = Math.round(h * ratio);
      if (handle.x === 'start') x += w - nw;
      w = nw;
    }
  }
  w = Math.max(SIDE_MIN, w);
  h = Math.max(SIDE_MIN, h);
  const placed = clampToCanvas({
    x: Math.round(x),
    y: Math.round(y),
    w: Math.round(w),
    h: Math.round(h),
  });
  return { rect: placed, guides, measures: measure(placed, others) };
}
