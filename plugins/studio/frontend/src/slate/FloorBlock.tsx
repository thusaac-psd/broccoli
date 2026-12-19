import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useEffect, useMemo } from 'react';

import { feedName } from '../feed/deliveries.ts';
import { hasResult, podium } from '../standing.ts';
import { scored } from './charts.ts';
import {
  bestCols,
  cellBox,
  fittedName,
  type FloorProps,
  layoutRooms,
  plan,
  runMarks,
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

/**
 * Where the teams sit: each room a grid of flat cells, every seat its
 * team's short name and what it has solved, the board's top three marked,
 * from the public board alone. Draws nothing until the contest seats
 * anyone.
 *
 * With a delivery feed chosen, each delivery the board already shows
 * solved draws as a dot in its problem's colour on the seat, and one on its
 * way as a line to it from the desk. Who carries it is never shown.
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
  if (!laid || laid.rooms.length === 0) return null;

  const cell = Math.min(320, laid.plan.cell);
  const cellH = cell * SHAPE.height;
  const size = Math.max(12, Math.min(28, Math.round(cellH * 0.4)));
  const showsScore = board ? scored(board) : false;
  // A seat too narrow for its figure shows the name alone, and the legend
  // says no more than the seats do.
  const figures = cell >= FIGURE_MIN;
  // The podium's key only once a seat stands on it.
  const podiumShown = laid.rooms.some((room) =>
    room.cells.some((seat) => seat.team && podium(seat.team) !== undefined),
  );
  const marks = laid.rooms.map((room) => runMarks(room, shown, cell));
  const feed = reader?.feeds?.find((f) => f.plugin_id === plugin);
  const feedLabel = feed ? feedName(lookup, feed) : null;
  // The legend names a mark only once one is drawn.
  const outShown = marks.some((m) => m.some((d) => d.from !== null));
  const handedShown = marks.some((m) => m.some((d) => d.state === 'handed'));

  return (
    <div className="bc-floor" data-cell={Math.round(cell)}>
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
                    ? seat.team.score
                    : seat.team.solved;
              const shown = figure !== undefined && figures;
              // The ems the name has once the rank and figure are set.
              const box = cellBox(room, seat.row, seat.col, cell);
              const ems =
                cell / size -
                SEAT.padding -
                (top !== undefined ? textEms(String(top)) + SEAT.gap : 0) -
                (shown ? textEms(String(figure)) + SEAT.gap : 0);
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
                  }}
                >
                  {top !== undefined ? <b className="rank">{top}</b> : null}
                  <span className="name">{fittedName(seat, ems)}</span>
                  {shown ? <span className="figure">{figure}</span> : null}
                </div>
              );
            })}
            {/* The desk is drawn over the lines, so they leave from its
                edge. */}
            {marks[i]!.length > 0 ? (
              <svg className="runs" aria-hidden="true">
                {marks[i]!.map((mark) =>
                  mark.from ? (
                    <line
                      key={`line-${mark.user_id}-${mark.problem_id}`}
                      x1={mark.from.x}
                      y1={mark.from.y}
                      x2={mark.x}
                      y2={mark.y}
                      style={{ stroke: mark.color }}
                    />
                  ) : null,
                )}
                {marks[i]!.map((mark) => (
                  <circle
                    key={`dot-${mark.user_id}-${mark.problem_id}`}
                    data-run={`${mark.user_id}:${mark.problem_id}`}
                    data-state={mark.state}
                    cx={mark.x}
                    cy={mark.y}
                    r={mark.r}
                    style={{ fill: mark.color }}
                  />
                ))}
              </svg>
            ) : null}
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
          </section>
        );
      })}
      <div className="legend" style={{ top: roomsH }}>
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
      </div>
    </div>
  );
}
