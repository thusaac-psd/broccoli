import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import {
  type PointerEvent as ReactPointerEvent,
  useEffect,
  useRef,
  useState,
} from 'react';

import type { Pictures } from '../../feed/use-screen-feed.ts';
import { type Block, CANVAS, type Slate } from '../model.ts';
import { SlateCanvas, type SlateData } from '../SlateCanvas.tsx';
import { place } from './ops.ts';
import {
  type Guide,
  type Handle,
  type Measure,
  type Rect,
  SAFE,
  snapMove,
  snapResize,
} from './snap.ts';

interface Props {
  slate: Slate;
  selected: ReadonlySet<string>;
  scale: number;
  data: SlateData;
  /** Draws the safe area, the margin a screen may crop. */
  safeArea: boolean;
  artwork: Pictures;
  /** Picks blocks; `toggle` adds or takes one away (Shift, Ctrl). */
  onSelect: (ids: string[], toggle: boolean) => void;
  /** A step of a drag or resize under way. */
  onGesture: (slate: Slate) => void;
  /** The drag or resize let go. */
  onCommit: (slate: Slate) => void;
  /** The drag or resize taken back (Escape, a lost pointer). */
  onCancel: () => void;
}

interface Gesture {
  pointer: number;
  startX: number;
  startY: number;
  /** Where each moving block started. */
  starts: Map<string, Rect>;
  /** The block whose edges snap; the rest move with it. */
  lead: string;
  handle: Handle | null;
  latest: Slate | null;
}

const HANDLES: Handle[] = [
  { x: 'start', y: 'start' },
  { x: null, y: 'start' },
  { x: 'end', y: 'start' },
  { x: 'end', y: null },
  { x: 'end', y: 'end' },
  { x: null, y: 'end' },
  { x: 'start', y: 'end' },
  { x: 'start', y: null },
];

const rectOf = (b: Block): Rect => ({ x: b.x, y: b.y, w: b.w, h: b.h });

/**
 * The slate as it goes on air, drawn by the overlay's own renderer, with
 * the editor's handles over it: drag to move, the handles to resize, both
 * snapping with guides; Alt places freely and Shift keeps a shape. Pointer
 * events, so a finger on a tablet moves and resizes too.
 */
export function EditorCanvas({
  slate,
  selected,
  scale,
  data,
  safeArea,
  artwork,
  onSelect,
  onGesture,
  onCommit,
  onCancel,
}: Props) {
  const { t } = useTranslation();
  const gesture = useRef<Gesture | null>(null);
  const [guides, setGuides] = useState<Guide[]>([]);
  const [measures, setMeasures] = useState<Measure[]>([]);
  const slateRef = useRef(slate);
  slateRef.current = slate;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && gesture.current) {
        // Escape takes back the gesture only; the selection stays.
        event.preventDefault();
        gesture.current = null;
        setGuides([]);
        setMeasures([]);
        onCancel();
      }
    };
    // In the capture phase: it runs before the editor's own keys.
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [onCancel]);

  const begin = (
    event: ReactPointerEvent,
    block: Block,
    handle: Handle | null,
  ) => {
    if (event.button !== 0) return;
    event.stopPropagation();
    const toggle = event.shiftKey || event.ctrlKey || event.metaKey;
    if (toggle && !handle) {
      onSelect([block.id], true);
      return;
    }
    const moving =
      handle || !selected.has(block.id) ? new Set([block.id]) : selected;
    if (!selected.has(block.id)) onSelect([block.id], false);
    const starts = new Map<string, Rect>();
    for (const b of slate.blocks) {
      if (moving.has(b.id) && !b.locked) starts.set(b.id, rectOf(b));
    }
    if (!starts.has(block.id)) return;
    (event.currentTarget as Element).setPointerCapture(event.pointerId);
    gesture.current = {
      pointer: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      starts,
      lead: block.id,
      handle,
      latest: null,
    };
  };

  const move = (event: ReactPointerEvent) => {
    const g = gesture.current;
    if (!g || g.pointer !== event.pointerId) return;
    const dx = (event.clientX - g.startX) / scale;
    const dy = (event.clientY - g.startY) / scale;
    const others = slateRef.current.blocks
      .filter((b) => !g.starts.has(b.id) && !b.hidden)
      .map(rectOf);
    const lead = g.starts.get(g.lead)!;
    let next = slateRef.current;
    if (g.handle) {
      const snapped = snapResize(lead, g.handle, dx, dy, others, {
        free: event.altKey,
        keepRatio: event.shiftKey,
      });
      next = place(next, g.lead, snapped.rect);
      setGuides(snapped.guides);
      setMeasures(snapped.measures);
    } else {
      const snapped = snapMove(
        { ...lead, x: lead.x + dx, y: lead.y + dy },
        others,
        { free: event.altKey },
      );
      const ox = snapped.rect.x - lead.x;
      const oy = snapped.rect.y - lead.y;
      for (const [id, start] of g.starts) {
        next = place(next, id, {
          ...start,
          x: Math.min(Math.max(0, start.x + ox), CANVAS.w - start.w),
          y: Math.min(Math.max(0, start.y + oy), CANVAS.h - start.h),
        });
      }
      setGuides(snapped.guides);
      setMeasures(g.starts.size === 1 ? snapped.measures : []);
    }
    g.latest = next;
    onGesture(next);
  };

  const end = (event: ReactPointerEvent) => {
    const g = gesture.current;
    if (!g || g.pointer !== event.pointerId) return;
    gesture.current = null;
    setGuides([]);
    setMeasures([]);
    if (g.latest) onCommit(g.latest);
  };

  const lost = (event: ReactPointerEvent) => {
    const g = gesture.current;
    if (!g || g.pointer !== event.pointerId) return;
    gesture.current = null;
    setGuides([]);
    setMeasures([]);
    onCancel();
  };

  const one =
    selected.size === 1
      ? slate.blocks.find((b) => selected.has(b.id) && !b.locked)
      : undefined;

  return (
    <div
      className="relative shrink-0"
      style={{ width: CANVAS.w * scale, height: CANVAS.h * scale }}
      data-testid="slate-canvas"
    >
      <div className="bc-monitor absolute inset-0 shadow-sm">
        <div
          className="bc-monitor-frame"
          style={{ transform: `scale(${scale})` }}
        >
          <div className="bc-screen">
            <SlateCanvas slate={slate} artwork={artwork} {...data} />
          </div>
        </div>
      </div>
      {safeArea ? (
        <div
          aria-hidden
          data-safe-area
          className="pointer-events-none absolute border border-dashed border-amber-400/80"
          style={{
            left: SAFE.x * scale,
            top: SAFE.y * scale,
            right: SAFE.x * scale,
            bottom: SAFE.y * scale,
          }}
        />
      ) : null}
      <div
        className="absolute inset-0 touch-none select-none"
        onPointerDown={(event) => {
          if (event.target === event.currentTarget && !event.shiftKey) {
            onSelect([], false);
          }
        }}
        onPointerMove={move}
        onPointerUp={end}
        onPointerCancel={lost}
      >
        {slate.blocks.map((block) =>
          block.hidden ? null : (
            <div
              key={block.id}
              role="button"
              tabIndex={-1}
              aria-label={t('studio.slates.editor.block', { id: block.id })}
              aria-pressed={selected.has(block.id)}
              data-edit-block={block.id}
              className={cn(
                'absolute outline-offset-0',
                block.locked ? 'cursor-default' : 'cursor-move',
                // Outside the block, so it never covers what the block draws.
                selected.has(block.id)
                  ? 'outline outline-2 outline-offset-[3px] outline-sky-500'
                  : 'hover:outline hover:outline-1 hover:outline-offset-[3px] hover:outline-sky-400/70',
              )}
              style={{
                left: block.x * scale,
                top: block.y * scale,
                width: block.w * scale,
                height: block.h * scale,
              }}
              onPointerDown={(event) => begin(event, block, null)}
            />
          ),
        )}
        {one
          ? HANDLES.map((handle) => (
              <div
                key={`${handle.x}-${handle.y}`}
                data-handle={`${handle.x ?? 'mid'}-${handle.y ?? 'mid'}`}
                className="absolute z-10 size-3 -translate-x-1/2 -translate-y-1/2 rounded-sm border border-sky-600 bg-white before:absolute before:-inset-2 before:content-['']"
                style={{
                  left:
                    (one.x +
                      (handle.x === 'start'
                        ? 0
                        : handle.x === 'end'
                          ? one.w
                          : one.w / 2)) *
                      scale +
                    outward(handle.x),
                  top:
                    (one.y +
                      (handle.y === 'start'
                        ? 0
                        : handle.y === 'end'
                          ? one.h
                          : one.h / 2)) *
                      scale +
                    outward(handle.y),
                  cursor: cursorOf(handle),
                }}
                onPointerDown={(event) => begin(event, one, handle)}
              />
            ))
          : null}
        {guides.map((guide, i) => (
          <GuideLine key={i} guide={guide} scale={scale} />
        ))}
        {measures.map((m, i) => (
          <MeasureLine key={`m${i}`} m={m} scale={scale} />
        ))}
      </div>
    </div>
  );
}

/** How far a handle sits out from the block's edge, in screen pixels: off
    the block, so it never covers its first or last letter. */
const HANDLE_OUT = 8;

function outward(side: 'start' | 'end' | null): number {
  return side === 'start' ? -HANDLE_OUT : side === 'end' ? HANDLE_OUT : 0;
}

function cursorOf(h: Handle): string {
  if (h.x && h.y) return h.x === h.y ? 'nwse-resize' : 'nesw-resize';
  return h.x ? 'ew-resize' : 'ns-resize';
}

function GuideLine({ guide, scale }: { guide: Guide; scale: number }) {
  const at = guide.at * scale;
  if (guide.kind === 'spacing') {
    // A gap label at the gap's middle, on the block's centre line.
    const mid = guide.from * scale;
    return (
      <span
        data-guide="spacing"
        className="pointer-events-none absolute -translate-x-1/2 -translate-y-1/2 rounded bg-fuchsia-600 px-1 text-xs text-white"
        style={
          guide.axis === 'x'
            ? { left: at - ((guide.gap ?? 0) * scale) / 2, top: mid }
            : { top: at - ((guide.gap ?? 0) * scale) / 2, left: mid }
        }
      >
        {Math.round(guide.gap ?? 0)}
      </span>
    );
  }
  return (
    <div
      data-guide={guide.axis}
      className="pointer-events-none absolute bg-fuchsia-500"
      style={
        guide.axis === 'x'
          ? {
              left: at,
              top: guide.from * scale,
              width: 1,
              height: (guide.to - guide.from) * scale,
            }
          : {
              top: at,
              left: guide.from * scale,
              height: 1,
              width: (guide.to - guide.from) * scale,
            }
      }
    />
  );
}

function MeasureLine({ m, scale }: { m: Measure; scale: number }) {
  const len = (m.to - m.from) * scale;
  const horizontal = m.axis === 'x';
  return (
    <div
      data-measure={m.axis}
      className="pointer-events-none absolute flex items-center justify-center border-sky-500/80"
      style={
        horizontal
          ? {
              left: m.from * scale,
              top: m.across * scale,
              width: len,
              height: 0,
              borderTopWidth: 1,
              borderStyle: 'dashed',
            }
          : {
              top: m.from * scale,
              left: m.across * scale,
              height: len,
              width: 0,
              borderLeftWidth: 1,
              borderStyle: 'dashed',
            }
      }
    >
      <span className="rounded bg-sky-600 px-1 text-xs text-white">
        {Math.round(m.to - m.from)}
      </span>
    </div>
  );
}
