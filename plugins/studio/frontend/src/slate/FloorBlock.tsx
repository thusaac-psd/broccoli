import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Faces, Swap } from '@broccoli/web-sdk/motion';
import { useEffect, useMemo, useRef, useState } from 'react';

import { scoreText } from '../cells.ts';
import { feedName } from '../feed/deliveries.ts';
import { hasResult, hidesTotals, isScored, podium } from '../standing.ts';
import {
  bestCols,
  cellBox,
  type Delivery,
  fitMarks,
  fittedName,
  type FloorProps,
  layoutRooms,
  plan,
  type Room,
  SHAPE,
  shownDeliveries,
  textEms,
} from './floor.ts';
import type { SlateData } from './SlateCanvas.tsx';

/** The narrowest seat that still shows its figure beside the name. */
const FIGURE_MIN = 96;

/** A seat's padding, and the gap beside its rank and figure, in ems, as
    `screen.css` sets them. */
const SEAT = { padding: 1, gap: 0.35 };

/** The line under the rooms that says what a seat shows. */
const LEGEND = 56;

/** A seat's row of delivery marks: inset from the tile's edges, the gap
    between marks, and the size of the "+n" that counts the rest, in slate
    pixels, as `screen.css` sets them. */
const MARKS = { inset: 4, gap: 3, more: 12 };

/** How long a balloon just sent out takes to travel from the desk to its
    seat, in milliseconds. */
export const FLIGHT_MS = 1500;

/** The size of a seat's delivery marks for a tile `cellH` tall: never under
    ten pixels, so a ring's hole stays open on the smallest seats. */
export const markSize = (cellH: number): number =>
  Math.max(10, Math.min(16, Math.round(cellH * 0.22)));

const deliveryKey = (d: Delivery) => `${d.user_id}:${d.problem_id}`;

/** A seat's marks as drawn: those that fit and the count of the rest. */
interface SeatMarks {
  shown: Delivery[];
  more: number;
}

/** Each seat's marks, by team, for seats `width` wide with marks `dot`
    wide. */
function seatMarks(
  shown: Delivery[],
  width: number,
  dot: number,
): Map<number, SeatMarks> {
  const byTeam = new Map<number, Delivery[]>();
  for (const d of shown) {
    const list = byTeam.get(d.user_id);
    if (list) list.push(d);
    else byTeam.set(d.user_id, [d]);
  }
  const row = width - 2 * MARKS.inset;
  const out = new Map<number, SeatMarks>();
  for (const [team, list] of byTeam) {
    const fit = fitMarks(
      list.length,
      row,
      dot,
      MARKS.gap,
      (n) => textEms(`+${n}`) * MARKS.more + MARKS.gap,
    );
    out.set(team, { shown: list.slice(0, fit.shown), more: fit.more });
  }
  return out;
}

/** A balloon on its way from a room's desk to a seat's mark, drawn once. */
interface Flight {
  key: string;
  room: string;
  color: string | undefined;
  from: { x: number; y: number };
  to: { x: number; y: number };
}

/** Where on `room` the mark for `d` sits, from the seat's marks: its own
    mark, or the "+n" that counts it. */
function markAt(
  room: Room,
  seat: { row: number; col: number },
  marks: SeatMarks,
  d: Delivery,
  cell: number,
  dot: number,
): { x: number; y: number } {
  const box = cellBox(room, seat.row, seat.col, cell);
  const i = marks.shown.findIndex((m) => deliveryKey(m) === deliveryKey(d));
  const at = i === -1 ? marks.shown.length : i;
  return {
    x: box.x + MARKS.inset + at * (dot + MARKS.gap) + dot / 2,
    y: box.y + box.h - MARKS.inset - dot / 2,
  };
}

/** The travelling dot of one flight: animates from the desk to the seat
    once, then leaves the seat's ring alone. */
function FlightDot({ flight, dot }: { flight: Flight; dot: number }) {
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof el.animate !== 'function') return;
    const dx = flight.to.x - flight.from.x;
    const dy = flight.to.y - flight.from.y;
    const run = el.animate(
      [
        { transform: 'translate(0, 0)', opacity: 1 },
        { transform: `translate(${dx}px, ${dy}px)`, opacity: 1 },
      ],
      {
        duration: FLIGHT_MS,
        easing: 'cubic-bezier(0.4, 0, 0.2, 1)',
        fill: 'forwards',
      },
    );
    return () => run.cancel();
  }, [flight]);
  return (
    <span
      ref={ref}
      className="flight"
      data-flight={flight.key}
      aria-hidden="true"
      style={{
        left: flight.from.x - dot / 2,
        top: flight.from.y - dot / 2,
        width: dot,
        height: dot,
        background: flight.color,
      }}
    />
  );
}

/**
 * Where the teams sit: each room a grid of flat cells, every seat its
 * team's short name and what it has solved, the board's top three marked,
 * from the public board alone. Draws nothing until the contest seats
 * anyone.
 *
 * With a delivery feed chosen, each delivery the board already shows
 * solved draws inside its seat, along the tile's bottom edge in the
 * board's problem order: a filled dot in its problem's colour once it is
 * at the seat, a gently pulsing ring while it is on its way. A seat with
 * more than fit shows "+n" for the rest. A balloon just sent out travels
 * once from the desk to its ring. Who carries it is never shown.
 */
export function FloorBlock({
  props,
  w,
  h,
  data,
}: {
  props: FloorProps;
  w: number;
  h: number;
  data: SlateData;
}) {
  const { t, lookup } = useTranslation();
  const plugin = props.deliveries ?? '';
  const reader = data.deliveries ?? null;
  const want = reader?.want;
  // The feed is read while a map that draws it is on a screen.
  useEffect(
    () => (plugin !== '' && want ? want(plugin) : undefined),
    [plugin, want],
  );
  const places = data.floor;
  const board = data.board;
  const roomsH = h - LEGEND;
  const laid = useMemo(() => {
    if (!places || places.length === 0) return null;
    const lay = (cols: number) => layoutRooms(places, board, props, () => cols);
    const sizes = lay(1).map((room) => room.cells.length);
    const cols =
      props.cols > 0 || props.rows > 0 || props.grid.trim() !== ''
        ? 1
        : bestCols(sizes, w, roomsH, lay);
    const rooms = lay(cols).filter((room) => room.cells.length > 0);
    return { rooms, plan: plan(rooms, w, roomsH) };
  }, [places, board, props, w, roomsH]);
  const listed = plugin !== '' && reader ? reader.of(plugin) : null;
  const shown = useMemo(() => shownDeliveries(listed, board), [listed, board]);
  const cell = laid ? Math.min(320, laid.plan.cell) : 0;
  const cellH = cell * SHAPE.height;
  const dot = markSize(cellH);
  const marks = useMemo(() => seatMarks(shown, cell, dot), [shown, cell, dot]);

  // A balloon sent out since the last read travels from its room's desk
  // once. The first read sends none, since its balloons left before the
  // map was on air; until the board is read too, no delivery is shown, so
  // that is no first read.
  const [flights, setFlights] = useState<Flight[]>([]);
  const sent = useRef<Set<string> | null>(null);
  const landings = useRef<ReturnType<typeof setTimeout>[]>([]);
  useEffect(() => {
    if (!listed || !board) {
      sent.current = null;
      return;
    }
    const out = new Set(
      shown.filter((d) => d.state === 'out').map(deliveryKey),
    );
    const before = sent.current;
    sent.current = out;
    if (!before || !laid) return;
    const fresh: Flight[] = [];
    for (const d of shown) {
      const key = deliveryKey(d);
      if (d.state !== 'out' || before.has(key)) continue;
      for (const room of laid.rooms) {
        const seat = room.cells.find((c) => c.place.user_id === d.user_id);
        if (!seat || !room.desk) continue;
        const desk = cellBox(room, room.desk.row, room.desk.col, cell);
        fresh.push({
          key,
          room: room.name,
          color: d.color,
          from: { x: desk.x + desk.w / 2, y: desk.y + desk.h / 2 },
          to: markAt(room, seat, marks.get(d.user_id)!, d, cell, dot),
        });
      }
    }
    if (fresh.length === 0) return;
    const keys = new Set(fresh.map((f) => f.key));
    setFlights((now) => [...now.filter((f) => !keys.has(f.key)), ...fresh]);
    landings.current.push(
      setTimeout(
        () => setFlights((now) => now.filter((f) => !fresh.includes(f))),
        FLIGHT_MS,
      ),
    );
  }, [listed, board, shown, laid, marks, cell, dot]);
  // A flight lands on its own timer, whatever redraws meanwhile.
  useEffect(() => {
    const timers = landings.current;
    return () => timers.forEach(clearTimeout);
  }, []);

  if (!laid || laid.rooms.length === 0) return null;

  const size = Math.max(12, Math.min(28, Math.round(cellH * 0.4)));
  const showsScore = board ? isScored(board) : false;
  // A seat too narrow for its figure, or on a board that hides it, shows the
  // name alone, and the legend says no more than the seats do.
  const figures = cell >= FIGURE_MIN && !(board && hidesTotals(board));
  // The podium's key only once a seat stands on it.
  const podiumShown = laid.rooms.some((room) =>
    room.cells.some((seat) => seat.team && podium(seat.team) !== undefined),
  );
  const feed = reader?.feeds?.find((f) => f.plugin_id === plugin);
  const feedLabel = feed ? feedName(lookup, feed) : null;
  // The legend names a mark only once one is drawn.
  const drawn = laid.rooms.flatMap((room) =>
    room.cells.flatMap((seat) => marks.get(seat.place.user_id)?.shown ?? []),
  );
  const outShown = drawn.some((d) => d.state === 'out');
  const handedShown = drawn.some((d) => d.state === 'handed');
  // Room under the name for the marks: the row and its inset.
  const markRoom = Math.max(dot, MARKS.more) + MARKS.inset;

  return (
    <div
      className="bc-floor"
      data-cell={Math.round(cell)}
      style={{ ['--bc-mark' as string]: `${dot}px` }}
    >
      {laid.rooms.map((room, i) => {
        const at = laid.plan.at[i]!;
        const desk = room.desk
          ? cellBox(room, room.desk.row, room.desk.col, cell)
          : null;
        return (
          <section
            key={room.name}
            className="room"
            data-room={room.name}
            style={{ left: at.x, top: at.y }}
          >
            {room.name ? <h3>{room.name}</h3> : null}
            {room.cells.map((seat) => {
              const top = seat.team ? podium(seat.team) : undefined;
              const figure =
                !seat.team || !hasResult(seat.team)
                  ? undefined
                  : showsScore
                    ? scoreText(seat.team.score ?? 0)
                    : seat.team.solved;
              const figureShown = figure !== undefined && figures;
              // The ems the name has once the rank and figure are set.
              const box = cellBox(room, seat.row, seat.col, cell);
              const ems =
                cell / size -
                SEAT.padding -
                (top !== undefined ? textEms(String(top)) + SEAT.gap : 0) -
                (figureShown ? textEms(String(figure)) + SEAT.gap : 0);
              const own = marks.get(seat.place.user_id);
              const name = fittedName(seat, ems);
              return (
                <div
                  key={seat.place.user_id}
                  className="seat"
                  data-team={seat.place.user_id}
                  data-top={top}
                  style={{
                    left: box.x,
                    top: box.y,
                    width: box.w,
                    height: box.h,
                    fontSize: size,
                    paddingBottom: own ? markRoom : undefined,
                  }}
                >
                  {/* The rank and the name the room leaves it are one
                      face: a seat reaching the podium, or leaving it,
                      plays the one look out and the other in, so neither
                      the rank nor the name it crowds out changes in one
                      frame. */}
                  <span className="swap lead">
                    <Faces
                      id={`${top ?? ''}:${name}`}
                      className="face"
                      as="span"
                    >
                      {top !== undefined ? <b className="rank">{top}</b> : null}
                      <span className="name">{name}</span>
                    </Faces>
                  </span>
                  {figureShown ? (
                    <span className="figure">
                      <Swap value={figure} />
                    </span>
                  ) : null}
                  {own ? (
                    <span className="marks" aria-hidden="true">
                      {own.shown.map((d) => (
                        <i
                          key={d.problem_id}
                          data-run={deliveryKey(d)}
                          data-state={d.state}
                          style={{ ['--bc-run' as string]: d.color }}
                        />
                      ))}
                      {own.more > 0 ? (
                        <em data-more={own.more}>+{own.more}</em>
                      ) : null}
                    </span>
                  ) : null}
                </div>
              );
            })}
            {desk && plugin !== '' ? (
              <div
                className="desk"
                style={{
                  left: desk.x,
                  top: desk.y,
                  width: desk.w,
                  height: desk.h,
                  fontSize: size,
                }}
              >
                {textEms(t('studio.slate.floor.desk')) <= cell / size - 1
                  ? t('studio.slate.floor.desk')
                  : null}
              </div>
            ) : null}
            {flights
              .filter((f) => f.room === room.name)
              .map((f) => (
                <FlightDot key={f.key} flight={f} dot={dot} />
              ))}
          </section>
        );
      })}
      {/* The legend is one face: a key coming or going plays the whole
          line out and the new one in, so no key appears in one frame. */}
      <div className="swap legend" style={{ top: roomsH }}>
        <Faces
          id={[
            podiumShown,
            outShown && feedLabel,
            handedShown && feedLabel,
            figures && showsScore,
          ].join('|')}
          className="face"
        >
          {podiumShown ? (
            <span>
              <i data-top="1" />
              {t('studio.slate.floor.top')}
            </span>
          ) : null}
          {outShown && feedLabel ? (
            <span>
              <i data-run="out" />
              {t('studio.slate.floor.runOut', { feed: feedLabel })}
            </span>
          ) : null}
          {handedShown && feedLabel ? (
            <span>
              <i data-run="handed" />
              {t('studio.slate.floor.runHanded', { feed: feedLabel })}
            </span>
          ) : null}
          {figures ? (
            <span>
              {showsScore
                ? t('studio.slate.floor.seatScore')
                : t('studio.slate.floor.seatSolved')}
            </span>
          ) : null}
        </Faces>
      </div>
    </div>
  );
}
