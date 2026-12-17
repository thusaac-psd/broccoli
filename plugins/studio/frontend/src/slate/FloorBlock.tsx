import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useMemo } from 'react';

import { hasResult, podium } from '../standing.ts';
import { scored } from './charts.ts';
import {
  bestCols,
  colAt,
  fittedName,
  type FloorProps,
  layoutRooms,
  plan,
  ROOM,
  SHAPE,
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
  const { t } = useTranslation();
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

  return (
    <div className="bc-floor" data-cell={Math.round(cell)}>
      {laid.rooms.map((room, i) => {
        const at = laid.plan.at[i]!;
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
                    left: colAt(room, seat.col) * cell,
                    top: ROOM.head + seat.row * (cellH + SHAPE.gap * cell),
                    width: cell,
                    height: cellH,
                    fontSize: size,
                  }}
                >
                  {top !== undefined ? <b className="rank">{top}</b> : null}
                  <span className="name">{fittedName(seat, ems)}</span>
                  {shown ? <span className="figure">{figure}</span> : null}
                </div>
              );
            })}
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
