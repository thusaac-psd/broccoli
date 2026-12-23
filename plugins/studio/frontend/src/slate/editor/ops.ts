// What the slate editor does to a slate: each a pure function from one
// slate to the next, so undo is a step back through them.

import { LIMITS } from '../../contract.gen.ts';
import type { Block, Slate } from '../model.ts';
import { clampToCanvas, type Rect } from './snap.ts';

/** The most blocks a slate holds, as the server checks. */
export const { BLOCKS_MAX } = LIMITS;

/** How far a duplicate or a paste lands from what it copies. */
export const OFFSET = 16;

const rectOf = (b: Block): Rect => ({ x: b.x, y: b.y, w: b.w, h: b.h });

/** An id no block of `slate` has, from `kind`: `text-3`. */
export function freshId(taken: Set<string>, kind: string): string {
  for (let n = 1; ; n++) {
    const id = `${kind}-${n}`;
    if (!taken.has(id)) return id;
  }
}

const ids = (slate: Slate) => new Set(slate.blocks.map((b) => b.id));

/** Changes the blocks in `chosen`, leaving the rest as they are. */
function each(
  slate: Slate,
  chosen: ReadonlySet<string>,
  change: (b: Block) => Block,
): Slate {
  return {
    ...slate,
    blocks: slate.blocks.map((b) => (chosen.has(b.id) ? change(b) : b)),
  };
}

const movable = (b: Block) => !b.locked;

/** Puts `block` on top, with a fresh id. Refused (the slate as it was)
    once the slate holds as many blocks as it may. */
export function add(slate: Slate, block: Omit<Block, 'id'>): Slate {
  if (slate.blocks.length >= BLOCKS_MAX) return slate;
  const id = freshId(ids(slate), block.kind);
  return { ...slate, blocks: [...slate.blocks, { ...block, id } as Block] };
}

/** Moves the chosen unlocked blocks by (`dx`, `dy`), each kept on the
    canvas. */
export function nudge(
  slate: Slate,
  chosen: ReadonlySet<string>,
  dx: number,
  dy: number,
): Slate {
  return each(slate, chosen, (b) =>
    movable(b)
      ? { ...b, ...clampToCanvas({ ...rectOf(b), x: b.x + dx, y: b.y + dy }) }
      : b,
  );
}

/** Sets one block's place and size. */
export function place(slate: Slate, id: string, rect: Rect): Slate {
  return each(slate, new Set([id]), (b) => ({ ...b, ...rect }));
}

export function remove(slate: Slate, chosen: ReadonlySet<string>): Slate {
  return {
    ...slate,
    blocks: slate.blocks.filter((b) => !chosen.has(b.id) || b.locked),
  };
}

/**
 * Copies of `blocks` on top, each with a fresh id and moved down and right
 * by [`OFFSET`] (kept on the canvas), unlocked and shown. Answers the slate
 * and the copies' ids; as many as fit under [`BLOCKS_MAX`] are added.
 */
export function insertCopies(
  slate: Slate,
  blocks: readonly Block[],
): { slate: Slate; added: string[] } {
  const taken = ids(slate);
  const added: string[] = [];
  const copies: Block[] = [];
  for (const b of blocks) {
    if (slate.blocks.length + copies.length >= BLOCKS_MAX) break;
    const id = freshId(taken, b.kind);
    taken.add(id);
    added.push(id);
    copies.push({
      ...structuredClone(b),
      id,
      locked: false,
      hidden: false,
      ...clampToCanvas({ ...rectOf(b), x: b.x + OFFSET, y: b.y + OFFSET }),
    });
  }
  return { slate: { ...slate, blocks: [...slate.blocks, ...copies] }, added };
}

export function duplicate(slate: Slate, chosen: ReadonlySet<string>) {
  return insertCopies(
    slate,
    slate.blocks.filter((b) => chosen.has(b.id)),
  );
}

export type Alignment =
  | 'left'
  | 'hcenter'
  | 'right'
  | 'top'
  | 'vcenter'
  | 'bottom';

/** Lines up the chosen unlocked blocks with the box around them all, or
    with the canvas when only one is chosen. */
export function align(
  slate: Slate,
  chosen: ReadonlySet<string>,
  how: Alignment,
): Slate {
  const picked = slate.blocks.filter((b) => chosen.has(b.id));
  if (picked.length === 0) return slate;
  const box =
    picked.length === 1
      ? { x0: 0, y0: 0, x1: 1920, y1: 1080 }
      : {
          x0: Math.min(...picked.map((b) => b.x)),
          y0: Math.min(...picked.map((b) => b.y)),
          x1: Math.max(...picked.map((b) => b.x + b.w)),
          y1: Math.max(...picked.map((b) => b.y + b.h)),
        };
  return each(slate, chosen, (b) => {
    if (!movable(b)) return b;
    switch (how) {
      case 'left':
        return { ...b, x: box.x0 };
      case 'right':
        return { ...b, x: box.x1 - b.w };
      case 'hcenter':
        return { ...b, x: Math.round((box.x0 + box.x1 - b.w) / 2) };
      case 'top':
        return { ...b, y: box.y0 };
      case 'bottom':
        return { ...b, y: box.y1 - b.h };
      case 'vcenter':
        return { ...b, y: Math.round((box.y0 + box.y1 - b.h) / 2) };
      default:
        return how satisfies never;
    }
  });
}

/** Spaces three or more chosen unlocked blocks evenly between the first
    and the last along `axis`, keeping those two in place. */
export function distribute(
  slate: Slate,
  chosen: ReadonlySet<string>,
  axis: 'x' | 'y',
): Slate {
  const picked = slate.blocks
    .filter((b) => chosen.has(b.id) && movable(b))
    .sort((a, b) => (axis === 'x' ? a.x - b.x : a.y - b.y));
  if (picked.length < 3) return slate;
  const len = (b: Block) => (axis === 'x' ? b.w : b.h);
  const pos = (b: Block) => (axis === 'x' ? b.x : b.y);
  const first = picked[0]!;
  const last = picked[picked.length - 1]!;
  const span = pos(last) + len(last) - pos(first);
  const used = picked.reduce((sum, b) => sum + len(b), 0);
  const gap = (span - used) / (picked.length - 1);
  const at = new Map<string, number>();
  let cursor = pos(first);
  for (const b of picked) {
    at.set(b.id, Math.round(cursor));
    cursor += len(b) + gap;
  }
  return each(slate, new Set(at.keys()), (b) =>
    axis === 'x' ? { ...b, x: at.get(b.id)! } : { ...b, y: at.get(b.id)! },
  );
}

/** Moves one block a step up (toward the top) or down the drawing order. */
export function restack(slate: Slate, id: string, by: 1 | -1): Slate {
  const from = slate.blocks.findIndex((b) => b.id === id);
  const to = from + by;
  if (from < 0 || to < 0 || to >= slate.blocks.length) return slate;
  const blocks = [...slate.blocks];
  [blocks[from], blocks[to]] = [blocks[to]!, blocks[from]!];
  return { ...slate, blocks };
}

/** Moves block `id` to `index` in the drawing order (0 is the bottom). */
export function moveTo(slate: Slate, id: string, index: number): Slate {
  const from = slate.blocks.findIndex((b) => b.id === id);
  if (from < 0) return slate;
  const to = Math.min(Math.max(0, index), slate.blocks.length - 1);
  if (to === from) return slate;
  const blocks = [...slate.blocks];
  const [moved] = blocks.splice(from, 1);
  blocks.splice(to, 0, moved!);
  return { ...slate, blocks };
}

/** Sets a flag on the chosen blocks. */
export function flag(
  slate: Slate,
  chosen: ReadonlySet<string>,
  key: 'locked' | 'hidden',
  value: boolean,
): Slate {
  return each(slate, chosen, (b) => ({ ...b, [key]: value }));
}

/** Changes one block's props. */
export function setProps(
  slate: Slate,
  id: string,
  patch: Record<string, unknown>,
): Slate {
  return each(
    slate,
    new Set([id]),
    (b) => ({ ...b, props: { ...b.props, ...patch } }) as Block,
  );
}
