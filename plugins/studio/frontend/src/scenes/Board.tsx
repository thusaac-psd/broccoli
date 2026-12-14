import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useEffect, useRef } from 'react';

import { boardCell } from '../cells.ts';
import type { BoardCell, BoardFeed, BoardRow } from '../feed/types.ts';
import { isScored } from '../standing.ts';

/** Rows the board shows at once: at most 12 on air, for a phone to read. */
export const BOARD_ROWS = 12;
const ROW_PX = 64;
/** The board's width less its fixed columns: what the team name and the
    cells share. */
const SHARED_PX = 1280 - 88 - 88;
const CELL_PX = 48;
const TEAM_MIN_PX = 240;

/**
 * Which rows the board shows: the `BOARD_ROWS` from `page` (0-based), or
 * the rows around `around` (a user id) when it is on the board.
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
        Math.min(at - Math.floor(BOARD_ROWS / 2) + 1, rows.length - BOARD_ROWS),
      );
    }
  }
  return { from, rows: rows.slice(from, from + BOARD_ROWS) };
}

interface BoardProps {
  board: BoardFeed;
  page?: number;
  around?: number;
  /** A cell about to open, outlined: its team and its problem's index. */
  armed?: { userId: number; problem: number } | null;
}

/**
 * The scoreboard: 1280 wide at the frame's top left. Rows slide to their
 * new place when ranks change, and a solve lights its cell once.
 */
export function Board({ board, page, around, armed = null }: BoardProps) {
  const { t } = useTranslation();
  const scored = isScored(board);
  const count = board.problems.length;
  const cellPx = Math.max(
    24,
    Math.min(
      CELL_PX,
      Math.floor((SHARED_PX - 56 - TEAM_MIN_PX) / Math.max(1, count)),
    ),
  );
  const columns = scored
    ? `88px minmax(0, 1fr) 144px repeat(${count}, ${cellPx}px)`
    : `88px minmax(0, 1fr) 56px 88px repeat(${count}, ${cellPx}px)`;
  const shown = boardWindow(board.rows, { page, around });

  // A cell that turned solved since the last board lights once.
  const seen = useRef(new Map<string, BoardCell['status']>());
  const lit = new Set<string>();
  for (const row of shown.rows) {
    row.cells.forEach((cell, j) => {
      const id = `${row.user_id}:${board.problems[j]?.id}`;
      const before = seen.current.get(id);
      if (
        before !== undefined &&
        before !== 'solved' &&
        cell.status === 'solved'
      ) {
        lit.add(id);
      }
    });
  }
  useEffect(() => {
    for (const row of board.rows) {
      row.cells.forEach((cell, j) => {
        seen.current.set(
          `${row.user_id}:${board.problems[j]?.id}`,
          cell.status,
        );
      });
    }
  }, [board]);

  return (
    <div className="panel board">
      <div className="head" style={{ gridTemplateColumns: columns }}>
        <div>{t('studio.screen.board.rank')}</div>
        <div className="t">
          {t('studio.screen.board.team')}
          {board.held_back ? (
            <span className="frozen">{t('studio.screen.board.held')}</span>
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
        {shown.rows.map((row, i) => (
          <div
            key={row.user_id}
            className={[
              'row',
              (shown.from + i) % 2 === 0 ? 'odd' : '',
              row.user_id === around ? 'featured' : '',
              row.disqualified ? 'out' : '',
            ].join(' ')}
            style={{
              gridTemplateColumns: columns,
              transform: `translateY(${i * ROW_PX}px)`,
            }}
          >
            <div className="rank">{row.rank ?? ''}</div>
            <div className="team">{row.display_name}</div>
            {scored ? (
              <div className="num">{row.score ?? ''}</div>
            ) : (
              <>
                <div className="num">{row.solved ?? ''}</div>
                <div className="pen">{row.penalty_minutes ?? ''}</div>
              </>
            )}
            {row.cells.map((cell, j) => {
              const look = boardCell(cell);
              const id = `${row.user_id}:${board.problems[j]?.id}`;
              return look ? (
                <div
                  key={id}
                  className={[
                    'cell',
                    look.kind,
                    armed?.userId === row.user_id && armed.problem === j
                      ? 'armed'
                      : '',
                  ].join(' ')}
                >
                  {look.sign}
                  {lit.has(id) ? <i className="flash" /> : null}
                </div>
              ) : (
                <div key={id} />
              );
            })}
          </div>
        ))}
      </div>
    </div>
  );
}
