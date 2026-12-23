import {
  FLIGHT_EASING,
  flightMs,
  type Move,
  plan,
} from '@broccoli/web-sdk/motion';
import { type RefObject, useEffect, useLayoutEffect, useRef } from 'react';

import { placesBefore } from '../board-places';
import type { StandingsEntry } from '../types';
import { useReducedMotion } from './useReducedMotion';

/** Twice the pace of a board on a big screen: this one is read and scrolled
    while it moves. */
const SPEED = 2;

const LIFTED_SHADOW =
  '0 0 0 1px hsl(var(--border)), 0 2px 10px rgb(0 0 0 / 0.25)';
const NO_SHADOW = '0 0 0 0 transparent, 0 0 0 transparent';

/** The page as last drawn. */
interface Drawn {
  view: string;
  order: number[];
  /** Each row's top in the table, in px, by team. */
  tops: Map<number, number>;
}

/** How far from its place a row in motion shows, in px. */
function displacement(el: HTMLElement): number {
  const { transform } = getComputedStyle(el);
  return transform === 'none' ? 0 : new DOMMatrixReadOnly(transform).m42;
}

/**
 * Moves the rows of a scoreboard page to their new places when a refresh
 * changes the order, as every moving board does (`plan`). The table body is
 * `body`, its moving rows carry `data-team`, and they draw an opaque
 * background, since rows pass over each other.
 *
 * Only a refresh of the page on screen moves rows. Another `view` (a page, a
 * search) and the first load draw them in place, and `loading` says the rows
 * still belong to the view before.
 */
export function useRankMotion(
  body: RefObject<HTMLTableSectionElement | null>,
  rows: readonly StandingsEntry[],
  {
    view,
    firstPage,
    loading,
  }: { view: string; firstPage: boolean; loading: boolean },
) {
  const reduced = useReducedMotion();
  const drawn = useRef<Drawn | null>(null);
  const running = useRef(new Map<number, Animation>());

  useLayoutEffect(() => {
    if (loading) return;
    const els = rowsOf(body.current);
    const prior = drawn.current;
    const order = rows.map((row) => row.user_id);
    const displaced = displacements(running.current, els);
    const tops = topsOf(body.current, els, displaced);
    drawn.current = { view, order, tops };

    const moves =
      prior?.view === view && !reduced
        ? plan(
            placesBefore(prior.order, order, firstPage),
            order,
            placesOnScreen(order, els),
            SPEED,
          )
        : null;
    if (!moves) {
      running.current.forEach((animation) => animation.cancel());
      running.current.clear();
      return;
    }

    // The viewer's own row, pinned above the page, goes once they climb onto
    // it: a row that keeps its place then slides as far as one that moves
    // a place.
    const planned = new Set(moves.map((move) => move.id));
    order.forEach((id, place) => {
      const top = prior?.tops.get(id);
      if (planned.has(id) || prior?.order[place] !== id) return;
      if (top === undefined || Math.abs(top - (tops.get(id) ?? top)) <= 1) {
        return;
      }
      moves.push({
        id,
        from: place,
        to: place,
        shownFrom: place,
        shownTo: place,
        delayMs: 0,
        ms: flightMs(1, SPEED),
        flies: false,
      });
    });

    const height = els.get(order[0])?.getBoundingClientRect().height ?? 0;
    const last = order.length - 1;
    const topOf = (place: number) =>
      (tops.get(order[Math.max(0, Math.min(last, place))]) ?? 0) +
      (Math.min(0, place) + Math.max(0, place - last)) * height;
    // Every read before any write. A row still in motion starts from where
    // it shows, so a refresh that cuts a move short never makes it jump.
    const starts = moves.map((move) => {
      const el = els.get(move.id)!;
      const top = prior?.tops.get(move.id);
      const shown =
        top === undefined
          ? topOf(move.shownFrom)
          : displaced.has(move.id)
            ? top + displaced.get(move.id)!
            : move.shownFrom === move.from
              ? top
              : topOf(move.shownFrom);
      const place = tops.get(move.id) ?? 0;
      const end = move.shownTo === move.to ? place : topOf(move.shownTo);
      return { move, el, from: shown - place, to: end - place };
    });
    // A row that keeps its place finishes the move it is in; one that
    // changes place out of view, or left the page, has nothing to show.
    const moving = new Set(moves.map((move) => move.id));
    running.current.forEach((animation, id) => {
      if (!moving.has(id) && prior?.order.indexOf(id) === order.indexOf(id)) {
        return;
      }
      animation.cancel();
      running.current.delete(id);
    });
    for (const { move, el, from, to } of starts) {
      const animation = fly(el, move, from, to, height);
      running.current.set(move.id, animation);
      animation.onfinish = () => {
        if (running.current.get(move.id) === animation) {
          running.current.delete(move.id);
        }
      };
    }
  }, [body, rows, view, firstPage, loading, reduced]);

  // Rows change height between refreshes too (the browser's text size, a
  // font that loads late): the next move starts from where they stand then.
  // Runs again with `rows`, as the table is gone while the board is empty.
  useEffect(() => {
    const table = body.current?.closest('table');
    if (!table) return;
    const observer = new ResizeObserver(() => {
      if (!drawn.current) return;
      const els = rowsOf(body.current);
      drawn.current.tops = topsOf(
        body.current,
        els,
        displacements(running.current, els),
      );
    });
    observer.observe(table);
    return () => observer.disconnect();
  }, [body, rows]);
}

/** The rows of the page that move, by team. */
function rowsOf(body: HTMLElement | null): Map<number, HTMLElement> {
  return new Map(
    Array.from(
      body?.querySelectorAll<HTMLElement>('tr[data-team]') ?? [],
      (el) => [Number(el.dataset.team), el],
    ),
  );
}

/** How far from its place each row in motion shows, in px. */
function displacements(
  running: Map<number, Animation>,
  els: Map<number, HTMLElement>,
): Map<number, number> {
  return new Map(
    [...running.keys()].map((id) => {
      const el = els.get(id);
      return [id, el ? displacement(el) : 0];
    }),
  );
}

/**
 * Each row's top in the table, whatever move it is in. Read in fractions of
 * a pixel, as rows are laid out: one rounded would cover its neighbour's
 * line.
 */
function topsOf(
  body: HTMLElement | null,
  els: Map<number, HTMLElement>,
  displaced: Map<number, number>,
): Map<number, number> {
  const origin = body?.closest('table')?.getBoundingClientRect().top ?? 0;
  return new Map(
    [...els].map(([id, el]) => [
      id,
      el.getBoundingClientRect().top - origin - (displaced.get(id) ?? 0),
    ]),
  );
}

/** The places in the browser's window: the first and past-the-last. */
function placesOnScreen(
  order: number[],
  els: Map<number, HTMLElement>,
): [number, number] {
  let from = order.length;
  let to = 0;
  order.forEach((id, place) => {
    const el = els.get(id);
    const table = el?.closest('table');
    if (!el || !table) return;
    const top = table.getBoundingClientRect().top + el.offsetTop;
    if (top + el.offsetHeight <= 0 || top >= window.innerHeight) return;
    from = Math.min(from, place);
    to = place + 1;
  });
  return [Math.min(from, to), to];
}

/** Moves a row from `from` to `to`, in px from its place. */
function fly(
  el: HTMLElement,
  move: Move,
  from: number,
  to: number,
  height: number,
): Animation {
  // A climbing row passes over the ones it overtakes.
  const zIndex = move.flies ? 3 : from > to ? 2 : 'auto';
  // A row cut short on its way has further to go than its plan has it.
  const places = Math.ceil(Math.abs(to - from) / Math.max(1, height) - 0.5);
  const planned = Math.abs(move.shownTo - move.shownFrom);
  const duration =
    places > planned ? Math.max(move.ms, flightMs(places, SPEED)) : move.ms;
  const boxShadow = move.flies ? LIFTED_SHADOW : NO_SHADOW;
  return el.animate(
    [
      { transform: `translateY(${from}px)`, zIndex, boxShadow: NO_SHADOW },
      { boxShadow, offset: 0.15 },
      { boxShadow, offset: 0.85 },
      { transform: `translateY(${to}px)`, zIndex, boxShadow: NO_SHADOW },
    ],
    {
      delay: move.delayMs,
      duration,
      easing: FLIGHT_EASING,
      fill: 'backwards',
    },
  );
}
