import {
  type PointerEvent as ReactPointerEvent,
  useRef,
  useState,
} from 'react';

/** Where a row being dragged would land: the gap before row `at` (the
    row count for after the last). */
export interface Gap {
  id: string;
  at: number;
}

/** The gap a pointer at `y` falls in, given each row's middle. */
const gapAt = (y: number, mids: number[]) => {
  const at = mids.findIndex((mid) => y < mid);
  return at < 0 ? mids.length : at;
};

/**
 * Rows of a list reordered by dragging a grip, with pointer events so a
 * finger works too. Each row carries `data-row`; `onDrop` gets the row's id
 * and its index in the list once moved.
 */
export function useReorder(
  ids: readonly string[],
  onDrop: (id: string, to: number) => void,
) {
  const drag = useRef<{ id: string; mids: number[] } | null>(null);
  const [gap, setGap] = useState<Gap | null>(null);
  const grip = (id: string) => ({
    onPointerDown: (event: ReactPointerEvent<HTMLElement>) => {
      if (event.button !== 0) return;
      const rows = event.currentTarget
        .closest('ul, ol')
        ?.querySelectorAll<HTMLElement>(':scope > [data-row]');
      if (!rows) return;
      const mids = [...rows].map((row) => {
        const r = row.getBoundingClientRect();
        return r.top + r.height / 2;
      });
      event.currentTarget.setPointerCapture(event.pointerId);
      drag.current = { id, mids };
      setGap({ id, at: gapAt(event.clientY, mids) });
    },
    onPointerMove: (event: ReactPointerEvent) => {
      const d = drag.current;
      if (d) setGap({ id: d.id, at: gapAt(event.clientY, d.mids) });
    },
    onPointerUp: (event: ReactPointerEvent) => {
      const d = drag.current;
      drag.current = null;
      setGap(null);
      if (!d) return;
      const from = ids.indexOf(d.id);
      const at = gapAt(event.clientY, d.mids);
      // The row's place once it is lifted out of the list.
      const to = at > from ? at - 1 : at;
      if (from >= 0 && to !== from) onDrop(d.id, to);
    },
    onPointerCancel: () => {
      drag.current = null;
      setGap(null);
    },
  });
  return { gap, grip };
}
