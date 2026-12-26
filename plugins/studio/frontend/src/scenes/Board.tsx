import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  FLIGHT_EASING,
  flightMs,
  type Move,
  plan,
  STEP_MS,
  Swap,
  wayAt,
} from '@broccoli/web-sdk/motion';
import {
  type CSSProperties,
  memo,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';

import {
  BOARD_ROWS,
  boardCell,
  boardColumns,
  cellDecimals,
  scoreText,
} from '../cells.ts';
import type { BoardFeed, BoardRow } from '../feed/types.ts';
import {
  cellId,
  type CellStates,
  cellStates,
  newlySolved,
  teamOfCell,
} from '../lit.ts';
import { figuresOf, isScored, standingOf } from '../standing.ts';
import { steady } from '../steady.ts';

/** A board row's height: one place. */
export const ROW_PX = 64;

/** The board's width less its fixed columns: what the team name and the
    cells share. */
const SHARED_PX = 1280 - 88 - 88;
const CELL_PX = 48;
/** A scored cell's room, where the problems leave it: a score to two
    decimals. */
const SCORE_CELL_PX = 72;
/** The type of a full-width cell's sign (`--bc-size-s`); a narrower cell's
    steps down with it, so three figures still fit. */
const SIGN_PX = 28;
const TEAM_MIN_PX = 240;
/** Rows kept in the page past each edge of the window, so a row that
    slides in is already there. */
const OVERSCAN = 3;
/** How far the travelling window moves before the rows in the page follow
    it: often enough that a row is in the page before it shows, rarely
    enough that a long climb renders a few dozen times, not every frame. */
const FOLLOW_ROWS = 1;

/** Rows kept past each edge of the travelling window: it can cover two
    places a frame at its fastest, and the page follows a frame or two
    behind. */
const TRAVEL_OVERSCAN = 6;

const NONE_LIT: ReadonlySet<string> = new Set();

/** The moves this board started on `el`: not its CSS transitions (a lift
    fading in) or animations (a cell lighting). */
function movesOf(el: Element): Animation[] {
  return el
    .getAnimations()
    .filter(
      (a) => !(a instanceof CSSTransition) && !(a instanceof CSSAnimation),
    );
}

/** How far ahead of the travelling window the page brings rows in: a few
    frames, the time a render takes to land, and four frames' worth when the
    machine is slower than that. */
const LOOK_AHEAD_MS = 120;

/**
 * Where an element shows now, mid-move or at rest, in px down the sheet.
 * A row's `translate` is an offset from the place it rested at when it
 * was set, `rest`: a render since may have moved its resting `transform`
 * to its new place, which the row does not show until its move runs.
 */
function shownY(el: HTMLElement, rest?: number): number {
  const style = getComputedStyle(el);
  const matrix = style.transform;
  const carried = movesOf(el).some((a) =>
    (a.effect as KeyframeEffect | null)
      ?.getKeyframes()
      .some((frame) => frame.transform !== undefined),
  );
  const moved =
    !carried && rest !== undefined
      ? rest * ROW_PX
      : !matrix || matrix === 'none'
        ? 0
        : new DOMMatrixReadOnly(matrix).m42;
  // A row waiting for the flier is held back by its `translate`.
  const held =
    style.translate === 'none'
      ? 0
      : parseFloat(style.translate.split(' ')[1] ?? '0');
  return moved + (Number.isFinite(held) ? held : 0);
}

const at = (place: number) => `translateY(${place * ROW_PX}px)`;

/**
 * How long a row's move takes over `way` px: as planned, or longer for a
 * row further from its new place than the plan has it (one a change cut
 * short, still on its way), so it moves no faster than its move would.
 * The flier keeps its time: the rows it passes are timed by it.
 */
function paced(move: Move, way: number): number {
  if (move.flies) return move.ms;
  const planned = Math.max(1, Math.abs(move.shownTo - move.shownFrom)) * ROW_PX;
  return move.ms * Math.max(1, Math.abs(way) / planned);
}

/**
 * Which rows the board shows: the `BOARD_ROWS` from `page` (0-based), or
 * the rows around `around` (a user id) when it is on the board, with it in
 * the middle.
 */
export function boardWindow(
  rows: BoardRow[],
  { page = 0, around }: { page?: number; around?: number },
): { from: number; rows: BoardRow[] } {
  let from = Math.max(0, page) * BOARD_ROWS;
  if (around !== undefined) {
    const at = rows.findIndex((row) => row.user_id === around);
    if (at >= 0) {
      from = Math.max(
        0,
        Math.min(
          at - Math.floor((BOARD_ROWS - 1) / 2),
          rows.length - BOARD_ROWS,
        ),
      );
    }
  }
  return { from, rows: rows.slice(from, from + BOARD_ROWS) };
}

/** One board's change from the last: who moves, and where the window goes. */
interface Change {
  /** Every row's place on the last board, by id. */
  before: Map<number, number>;
  /** The window's first place on the last board. */
  beforeFrom: number;
  moves: Map<number, Move>;
  flier: Move | undefined;
  /** The window travels with the flier, in step with it. */
  follows: boolean;
  /** Whether anything moves at all. */
  moving: boolean;
}

interface BoardProps {
  board: BoardFeed;
  page?: number;
  around?: number;
  /** A cell about to open, outlined: its team and its problem's index. */
  armed?: { userId: number; problem: number } | null;
}

/**
 * The scoreboard: 1280 wide at the frame's top left, a window of
 * `BOARD_ROWS` places over a sheet of every place. A row whose place
 * changes never jumps: the row that moves furthest lifts and flies the whole
 * way, the rows it passes step aside as it reaches them, and when the
 * window is centred on it the window travels with it. A move cut short by
 * the next carries on from where every row shows. A solve lights its cell
 * once.
 */
export function Board({ board: read, page, around, armed = null }: BoardProps) {
  const { t } = useTranslation();
  // The feed is read every few seconds: what did not change stays the
  // object already drawn, so an unchanged row is not drawn again. A read
  // is compared with the last once, however often the board draws it.
  const drawn = useRef<{ read: BoardFeed; board: BoardFeed } | null>(null);
  const board =
    drawn.current?.read === read
      ? drawn.current.board
      : steady(drawn.current?.board ?? null, read);
  useLayoutEffect(() => {
    drawn.current = { read, board };
  });
  const scored = isScored(board);
  const count = board.problems.length;
  const cellPx = Math.max(
    24,
    Math.min(
      scored ? SCORE_CELL_PX : CELL_PX,
      Math.floor((SHARED_PX - 56 - TEAM_MIN_PX) / Math.max(1, count)),
    ),
  );
  const columns = boardColumns(scored, count, cellPx);
  const shown = boardWindow(board.rows, { page, around });
  const from = shown.from;
  const places = useMemo(
    () => new Map(board.rows.map((row, i) => [row.user_id, i])),
    [board],
  );

  // The board and window last drawn, which the next change moves from.
  const last = useRef<{ places: Map<number, number>; from: number } | null>(
    null,
  );
  // The change in flight, which a board that moves nothing leaves going: a
  // feed read again unchanged mid-climb must not stop it.
  const flight = useRef<Change | null>(null);
  const change = useMemo<Change>(() => {
    const prior = last.current ?? { places, from };
    const order = board.rows.map((row) => row.user_id);
    const pan = from - prior.from;
    const centred = plan(prior.places, order).find((move) => move.flies);
    const follows = pan !== 0 && centred !== undefined && centred.id === around;
    // A row from or to a place out of view starts or ends just past the
    // edge of the places the window shows on its way.
    const moves = plan(
      prior.places,
      order,
      follows
        ? undefined
        : [Math.min(prior.from, from), Math.max(prior.from, from) + BOARD_ROWS],
    );
    const moving = moves.length > 0 || pan !== 0;
    if (!moving && flight.current) return flight.current;
    return {
      before: prior.places,
      beforeFrom: prior.from,
      moves: new Map(moves.map((move) => [move.id, move])),
      flier: moves.find((move) => move.flies),
      follows,
      moving,
    };
  }, [board, from]);

  // While a change moves: where the travelling window is (its first
  // place), and whether it has landed.
  // The travelling window while a change moves it: where it is, by its
  // animation's clock, `ms` from now, and how far ahead to look.
  const camera = useRef<{
    change: Change;
    place: (ms: number) => number;
    lookAhead: () => number;
  } | null>(null);
  const [view, setView] = useState<{ change: Change; top: number } | null>(
    null,
  );
  const [landed, setLanded] = useState<Change | null>(null);
  // Rows besides the flier that a change finds more than a place from
  // where they go, one an earlier change left on its way: they pass rows
  // already at rest, so they ride lifted over them, as the flier does.
  const [lifted, setLifted] = useState<{
    change: Change;
    ids: Set<number>;
  } | null>(null);
  const moving = change.moving && landed !== change;
  // Asked of the window's own clock at each render, not of the last frame
  // that asked for one, so the page is right however late the render. A
  // change that comes while the window travels starts where the window
  // shows, by the clock of the move it takes over from.
  const cam =
    camera.current?.change === change || (camera.current && change.moving)
      ? camera.current
      : null;
  const top = cam
    ? cam.place(0)
    : view?.change === change
      ? view.top
      : change.beforeFrom;
  const ahead = cam ? cam.place(cam.lookAhead()) : top;

  // The rows in the page: those at or passing through the places the
  // window shows now or will show, so a long climb keeps a few dozen rows
  // in the page, not every row it passes.
  const near = (place: number | undefined, first: number, extra = OVERSCAN) =>
    place !== undefined &&
    place >= first - extra &&
    place < first + BOARD_ROWS + extra;
  const kept = board.rows
    .map((row, i) => ({ row, i }))
    .filter(({ row, i }) => {
      if (near(i, from)) return true;
      if (!moving) return false;
      const move = change.moves.get(row.user_id);
      if (move?.flies) return true;
      const travelled = (place: number | undefined) =>
        place !== undefined &&
        place >= Math.min(top, ahead) - TRAVEL_OVERSCAN &&
        place < Math.max(top, ahead) + BOARD_ROWS + TRAVEL_OVERSCAN;
      return (
        travelled(i) ||
        travelled(change.before.get(row.user_id)) ||
        (move !== undefined &&
          !change.follows &&
          (near(move.shownFrom, top) || near(move.shownTo, top)))
      );
    })
    // In the page in a fixed order, whatever their places: a row the page
    // moves among its siblings would lose its move and jump.
    .sort((a, b) => a.row.user_id - b.row.user_id);

  const sheet = useRef<HTMLDivElement>(null);
  const els = useRef(new Map<number, HTMLDivElement>());
  const bind = useCallback((id: number, el: HTMLDivElement | null) => {
    if (el) els.current.set(id, el);
    else els.current.delete(id);
  }, []);

  // The change in motion: the animation whose clock the rest keep, and
  // the element each row's move began on.
  const motion = useRef<{
    change: Change;
    lead: Animation | null;
    begun: Map<number, HTMLElement>;
    /** Every move started, so the frame loop asks them, not the page. */
    started: Animation[];
    /** Rows held for the flier, by id: how far above their place, in px. */
    waiting: Map<number, number>;
  } | null>(null);

  /**
   * Starts `id`'s move from `y` px, as far into it as the change is: a row
   * the flier has yet to reach holds its place until it does.
   */
  const begin = (id: number, el: HTMLElement, y: number) => {
    const m = motion.current;
    const move = m?.change.moves.get(id);
    if (!m || !move) return;
    m.begun.set(id, el);
    const time = m.lead?.currentTime;
    const now = typeof time === 'number' ? time : 0;
    if (now >= move.delayMs + move.ms) return;
    if (move.delayMs > 0) {
      // A row the flier passes: held where it was by a `translate` over
      // its new place, with no animation of its own until the flier
      // reaches it, so a long climb runs a handful of animations at a
      // time, not one for every row it passes.
      const place = places.get(id) ?? 0;
      const held = y - place * ROW_PX;
      if (now < move.delayMs) {
        el.style.translate = `0 ${held}px`;
        m.waiting.set(id, held);
      } else {
        step(id, el, held, now);
      }
      return;
    }
    const anim = el.animate(
      [{ transform: `translateY(${y}px)` }, { transform: at(move.shownTo) }],
      {
        duration: paced(move, move.shownTo * ROW_PX - y),
        easing: FLIGHT_EASING,
        fill: 'backwards',
      },
    );
    anim.currentTime = now;
    if (m.lead?.playState === 'paused') anim.pause();
    m.lead ??= anim;
    m.started.push(anim);
  };

  /** A held row steps to its new place, `now` into the change. */
  const step = (id: number, el: HTMLElement, held: number, now: number) => {
    const m = motion.current;
    const move = m?.change.moves.get(id);
    if (!m || !move) return;
    m.waiting.delete(id);
    el.style.translate = '';
    const to = (move.shownTo - (places.get(id) ?? 0)) * ROW_PX;
    const anim = el.animate(
      [{ translate: `0 ${held}px` }, { translate: `0 ${to}px` }],
      { duration: paced(move, to - held), easing: FLIGHT_EASING },
    );
    anim.currentTime = Math.max(0, now - move.delayMs);
    if (m.lead?.playState === 'paused') anim.pause();
    m.started.push(anim);
  };

  useLayoutEffect(() => {
    last.current = { places, from };
    if (!change.moving) return;
    // Every read before any write: each row and the sheet start from where
    // they show now, so a move cut short by the next never jumps.
    const starts = [...els.current].map(([id, el]) => {
      const displaced = movesOf(el).length > 0 || el.style.translate !== '';
      const place = change.moves.get(id)?.shownFrom ?? places.get(id) ?? 0;
      return {
        id,
        el,
        displaced,
        y: displaced ? shownY(el, change.before.get(id)) : place * ROW_PX,
      };
    });
    const sheetEl = sheet.current;
    const sheetY =
      sheetEl && movesOf(sheetEl).length
        ? shownY(sheetEl)
        : -change.beforeFrom * ROW_PX;
    const m = {
      change,
      lead: null as Animation | null,
      begun: new Map<number, HTMLElement>(),
      started: [] as Animation[],
      waiting: new Map<number, number>(),
    };
    motion.current = m;
    flight.current = change;
    for (const { el } of starts) {
      movesOf(el).forEach((a) => a.cancel());
      el.style.translate = '';
    }
    // Longest way first: a row is lifted when it changes order with a row
    // not lifted, so rows that move together stay on the board's level.
    const ways = starts
      .filter(({ id }) => id !== change.flier?.id)
      .map(({ id, y }) => ({
        id,
        y,
        to: (change.moves.get(id)?.shownTo ?? places.get(id) ?? 0) * ROW_PX,
      }));
    const raised = new Set<number>();
    for (const way of [...ways].sort(
      (a, b) => Math.abs(b.to - b.y) - Math.abs(a.to - a.y),
    )) {
      if (Math.abs(way.to - way.y) <= ROW_PX + 1) break;
      if (
        ways.some(
          (other) =>
            other.id !== way.id &&
            !raised.has(other.id) &&
            Math.sign(way.y - other.y) !== Math.sign(way.to - other.to),
        )
      ) {
        raised.add(way.id);
      }
    }
    setLifted({ change, ids: raised });
    // The flier's clock leads: the rows it passes are timed by it.
    const flier = change.flier;
    const flierStart = flier && starts.find((start) => start.id === flier.id);
    if (flierStart) begin(flier.id, flierStart.el, flierStart.y);
    const pan = from - change.beforeFrom;
    // A window still travelling when the board changes travels on to its
    // place, though the board's own window has not moved since.
    const travelling = Boolean(sheetEl && movesOf(sheetEl).length > 0);
    const way = Math.abs(sheetY + from * ROW_PX) / ROW_PX;
    let sheetAnim: Animation | null = null;
    if (sheetEl && (pan !== 0 || travelling)) {
      movesOf(sheetEl).forEach((a) => a.cancel());
      const anim = sheetEl.animate(
        [
          { transform: `translateY(${sheetY}px)` },
          { transform: `translateY(${-from * ROW_PX}px)` },
        ],
        {
          duration:
            change.follows && flier ? flier.ms : flightMs(Math.ceil(way)),
          easing: FLIGHT_EASING,
        },
      );
      m.lead ??= anim;
      m.started.push(anim);
      sheetAnim = anim;
    }
    for (const { id, el, y, displaced } of starts) {
      if (id === flier?.id) continue;
      if (change.moves.has(id)) {
        begin(id, el, y);
      } else if (displaced) {
        // Moving when the board changed, though its place did not: it
        // finishes the way from where it shows.
        m.started.push(
          el.animate(
            [
              { transform: `translateY(${y}px)` },
              { transform: at(places.get(id) ?? 0) },
            ],
            { duration: STEP_MS, easing: FLIGHT_EASING },
          ),
        );
      }
    }

    // Each frame while the change moves: the window's rows follow it, and
    // the flier's rank counts the places it passes. Both are worked out
    // from the moves' own clocks, so a frame reads no style from the page.
    const flierEl = flier ? els.current.get(flier.id) : undefined;
    const rankEl = flierEl?.querySelector<HTMLElement>('.rank');
    const counts = Boolean(rankEl?.textContent);
    const flierAnim = flier && m.lead !== sheetAnim ? m.lead : null;
    const flierY0 = flierStart?.y ?? 0;
    const sheetMs = sheetAnim
      ? Number(sheetAnim.effect?.getTiming().duration)
      : 0;
    let frameAt = performance.now();
    let frameMs = 16;
    if (sheetAnim) {
      const anim = sheetAnim;
      camera.current = {
        change,
        place: (ms) => {
          const time = Number(anim.currentTime ?? sheetMs) + ms;
          const y =
            sheetY +
            (-from * ROW_PX - sheetY) * wayAt(sheetMs > 0 ? time / sheetMs : 1);
          return Math.round(-y / ROW_PX);
        },
        lookAhead: () => Math.max(LOOK_AHEAD_MS, 4 * frameMs),
      };
    }
    /** Where an animation from `y0` to `y1` px over `ms` shows now. */
    const along = (anim: Animation, y0: number, y1: number, ms: number) => {
      const time = Number(anim.currentTime ?? 0);
      return y0 + (y1 - y0) * wayAt(ms > 0 ? time / ms : 1);
    };
    let frame = 0;
    let shownTop = change.beforeFrom;
    let passing = '';
    const tick = () => {
      const stamp = performance.now();
      frameMs = stamp - frameAt;
      frameAt = stamp;
      const time = m.lead?.currentTime;
      const now = typeof time === 'number' ? time : 0;
      for (const [id, held] of m.waiting) {
        if (now < change.moves.get(id)!.delayMs) continue;
        const el = els.current.get(id);
        if (el) step(id, el, held, now);
        else m.waiting.delete(id);
      }
      if (sheetAnim && sheetAnim.playState !== 'finished') {
        const first = camera.current!.place(0);
        if (Math.abs(first - shownTop) >= FOLLOW_ROWS) {
          // The window has moved on: render, so the rows it is coming to
          // are in the page before it reaches them.
          shownTop = first;
          setView({ change, top: first });
        }
      }
      if (rankEl && counts && flier && flierAnim) {
        const y = along(flierAnim, flierY0, flier.shownTo * ROW_PX, flier.ms);
        const place = Math.max(
          0,
          Math.min(board.rows.length - 1, Math.round(y / ROW_PX)),
        );
        // The number the row it passes shows; past a row that shows none,
        // the count holds.
        const shown = board.rows[place] && standingOf(board.rows[place]);
        const text = shown ? String(shown.place) : passing;
        if (text !== passing) {
          passing = text;
          rankEl.dataset.passing = text;
        }
      }
      // A row the window has left is out of the page: its move no longer
      // shows, so the board does not wait for it.
      m.started = m.started.filter(
        (a) =>
          a.playState !== 'finished' &&
          (a.effect as KeyframeEffect | null)?.target?.isConnected,
      );
      if (m.waiting.size > 0 || m.started.length > 0) {
        frame = requestAnimationFrame(tick);
        return;
      }
      if (rankEl) delete rankEl.dataset.passing;
      flight.current = null;
      camera.current = null;
      setLanded(change);
    };
    frame = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(frame);
      if (rankEl) delete rankEl.dataset.passing;
    };
  }, [change]);

  // A row the travelling window brings into the page mid-move, the first
  // time or again after it left, starts as far into its move as the change
  // is.
  useLayoutEffect(() => {
    const m = motion.current;
    if (!m || m.change !== change || !moving) return;
    for (const [id, el] of els.current) {
      const move = change.moves.get(id);
      if (!move || m.begun.get(id) === el) continue;
      begin(id, el, move.shownFrom * ROW_PX);
    }
  });

  // A cell on screen that turned solved since the last board lights once,
  // through every render its light lasts, and is dark again once it ends.
  const [lit, setLit] = useState<ReadonlySet<string>>(NONE_LIT);
  const seen = useRef<CellStates | null>(null);
  useLayoutEffect(() => {
    const solved = seen.current ? newlySolved(seen.current, board) : [];
    seen.current = cellStates(board);
    const inView = new Set(shown.rows.map((row) => row.user_id));
    // A row that left the view took its light with it: coming back later,
    // it does not light again.
    setLit((was) => {
      const now = [...was, ...solved].filter((id) =>
        inView.has(teamOfCell(id)),
      );
      return now.length === 0 && was.size === 0 ? was : new Set(now);
    });
  }, [board]);
  const dark = useCallback((id: string) => {
    setLit((was) => {
      const left = new Set(was);
      left.delete(id);
      return left;
    });
  }, []);

  const flying = moving ? change.flier?.id : undefined;
  const riding = moving && lifted?.change === change ? lifted.ids : null;
  // Rows that flew or rode lifted and have reached their places: they
  // hover there a moment, then drop onto the board.
  const settling =
    !moving && landed === change
      ? (id: number) =>
          id === change.flier?.id ||
          (lifted?.change === change && lifted.ids.has(id))
      : () => false;
  if (!board.full && board.rows.length === 0) {
    return (
      <div className="panel board">
        <div className="withheld">
          {t('studio.screen.board.standingsHidden')}
        </div>
      </div>
    );
  }
  return (
    <div className="panel board">
      <div className="head" style={{ gridTemplateColumns: columns }}>
        <div>{t('studio.screen.board.rank')}</div>
        <div className="t">
          {t('studio.screen.board.team')}
          {board.held_back ? (
            <span className="frozen">{t('studio.screen.board.held')}</span>
          ) : board.problem_results_hidden ? (
            <span className="frozen">
              {t('studio.screen.board.resultsHidden')}
            </span>
          ) : null}
        </div>
        {scored ? (
          <div>{t('studio.screen.board.score')}</div>
        ) : (
          <>
            <div>{t('studio.screen.board.solved')}</div>
            <div>{t('studio.screen.board.penalty')}</div>
          </>
        )}
        {board.problems.map((problem) => (
          <div key={problem.id}>{problem.label}</div>
        ))}
      </div>
      <div className="rows" style={{ height: shown.rows.length * ROW_PX }}>
        <div
          ref={sheet}
          className="sheet"
          style={{
            height: board.rows.length * ROW_PX,
            transform: `translateY(${-from * ROW_PX}px)`,
          }}
        >
          {kept.map(({ row, i }) => (
            <Line
              key={row.user_id}
              row={row}
              place={i}
              problems={board.problems}
              columns={columns}
              scored={scored}
              featured={row.user_id === around}
              flying={row.user_id === flying}
              lifted={riding?.has(row.user_id) ?? false}
              landing={settling(row.user_id)}
              armed={armed?.userId === row.user_id ? armed.problem : null}
              decimals={cellDecimals(cellPx)}
              signPx={Math.floor(SIGN_PX * Math.min(1, cellPx / CELL_PX))}
              lit={[...lit]
                .filter((id) => teamOfCell(id) === row.user_id)
                .join(' ')}
              dark={dark}
              bind={bind}
              offView={!moving && (i < from || i >= from + BOARD_ROWS)}
            />
          ))}
        </div>
      </div>
    </div>
  );
}

interface LineProps {
  row: BoardRow;
  place: number;
  problems: BoardFeed['problems'];
  columns: string;
  scored: boolean;
  featured: boolean;
  flying: boolean;
  /** Passing rows at rest on its way to its place, lifted over them. */
  lifted: boolean;
  /** At its place after flying or riding lifted: it hovers, then drops. */
  landing: boolean;
  /** The index of this row's cell about to open, if any. */
  armed: number | null;
  /** How many decimals a score has room for in a cell. */
  decimals: number;
  /** The size a cell's sign sets at. */
  signPx: number;
  /** The ids of this row's cells that light, space-separated. */
  lit: string;
  /** A cell's light has ended. */
  dark: (id: string) => void;
  bind: (id: number, el: HTMLDivElement | null) => void;
  /** Kept in the page just past the window's edge, so a move finds it. */
  offView: boolean;
}

/** One team's row, drawn again only when what it shows changes. */
const Line = memo(function Line({
  row,
  place,
  problems,
  columns,
  scored,
  featured,
  flying,
  lifted,
  landing,
  armed,
  decimals,
  signPx,
  lit,
  dark,
  bind,
  offView,
}: LineProps) {
  const id = row.user_id;
  const ref = useCallback(
    (el: HTMLDivElement | null) => bind(id, el),
    [bind, id],
  );
  const figures = figuresOf(row);
  const standing = standingOf(row);
  return (
    <div
      ref={ref}
      className={[
        'row',
        featured ? 'featured' : '',
        flying ? 'flying' : '',
        lifted ? 'lifted' : '',
        landing ? 'landing' : '',
        row.disqualified ? 'out' : '',
      ].join(' ')}
      style={{ gridTemplateColumns: columns, transform: at(place) }}
      aria-hidden={offView || undefined}
    >
      <div className={standing && !standing.final ? 'rank so-far' : 'rank'}>
        <Swap value={standing?.place} />
      </div>
      <div className="team">{row.display_name}</div>
      {scored ? (
        <div className="num">
          <Swap
            value={
              figures.score === undefined ? undefined : scoreText(figures.score)
            }
          />
        </div>
      ) : (
        <>
          <div className="num">
            <Swap value={figures.solved} />
          </div>
          <div className="pen">
            <Swap value={figures.penalty} />
          </div>
        </>
      )}
      {row.cells.map((cell, j) => {
        const look = boardCell(cell, decimals);
        const key = cellId(id, problems[j]?.id);
        return look ? (
          <div
            key={key}
            className={['cell', look.kind, armed === j ? 'armed' : ''].join(
              ' ',
            )}
            style={{ '--bc-cell': j, fontSize: signPx } as CSSProperties}
          >
            <Swap value={look.sign} />
            {lit.split(' ').includes(key) ? (
              <i className="flash" onAnimationEnd={() => dark(key)} />
            ) : null}
          </div>
        ) : (
          <div
            key={key}
            className="gap"
            style={{ '--bc-cell': j } as CSSProperties}
          >
            {/* The sign a cell showed leaves as the cell empties. */}
            <Swap value={null} />
          </div>
        );
      })}
    </div>
  );
});
