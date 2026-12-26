import { useTranslation } from '@broccoli/web-sdk/i18n';

import { contestClock, contestTime, formatClock } from '../clock.ts';
import { placeOf, podium } from '../standing.ts';
import { TILE_SECONDS } from './model.ts';
import type { SlateData } from './SlateCanvas.tsx';
import {
  BAND,
  cellLook,
  legendOf,
  LETTER_MIN,
  pageAt,
  TILE,
  tileFigure,
  tileGrid,
} from './tiles.ts';

/** A tile's rank box and padding, in slate pixels, as `screen.css` sets
    them: the cell strip and the letters over it start after the box. */
const STRIP = { left: 80, right: 20, gap: 4 } as const;

/**
 * The public board as team tiles, a page at a time in rank order: the
 * first page longest, then each in turn, the way every screen turns
 * together. Shows only what the board shows; while results are frozen,
 * a try after the freeze is a cell with no result. Draws nothing until the
 * whole board is read, as the charts do, so a feed that lists only the
 * reader's own row never shows as a one-team board.
 */
export function TilesBlock({
  props,
  w,
  h,
  data,
}: {
  props: { seconds?: number; top_hold?: 1 | 2 };
  w: number;
  h: number;
  data: SlateData;
}) {
  const { t } = useTranslation();
  const board = data.board;
  if (!board?.full) return null;
  const { cols, rows } = tileGrid(w, h);
  const perPage = cols * rows;
  const { page, pages } = pageAt(
    data.turn ?? data.now,
    board.rows.length,
    perPage,
    props.seconds ?? TILE_SECONDS.start,
    props.top_hold ?? 2,
  );
  const from = page * perPage;
  const shown = board.rows.slice(from, from + perPage);
  const tileW = (w - (cols - 1) * TILE.colGap) / cols;
  const problems = board.problems.length;
  const cellW =
    problems > 0
      ? (tileW - STRIP.left - STRIP.right - (problems - 1) * STRIP.gap) /
        problems
      : 0;
  const letters = cellW >= LETTER_MIN;

  const clock = contestClock(data.contest, data.now, board.holds_from_seconds);
  const clockText = (() => {
    switch (clock.state) {
      case 'before':
        return t('studio.slate.tiles.toStart', {
          time: formatClock(clock.leftMs),
        });
      case 'running':
        return t('studio.slate.tiles.left', {
          time: formatClock(clock.leftMs),
        });
      case 'paused':
        return t('studio.screen.bar.paused');
      case 'ended':
        return t('studio.screen.bar.ended');
      default:
        return clock.state satisfies never;
    }
  })();
  const frozenAt =
    board.held_back && board.holds_from_seconds !== undefined
      ? contestTime(board.holds_from_seconds)
      : null;

  return (
    <div className="bc-tiles" data-page={page} data-pages={pages}>
      <div className="state" style={{ height: BAND.head }}>
        <b>{clockText}</b>
        {frozenAt !== null ? (
          <span>{t('studio.slate.tiles.frozenAt', { time: frozenAt })}</span>
        ) : null}
      </div>
      <div
        className="cols"
        style={{ gridTemplateColumns: `repeat(${cols}, 1fr)` }}
      >
        {Array.from({ length: cols }, (_, col) => {
          const tiles = shown.slice(col * rows, (col + 1) * rows);
          if (tiles.length === 0) return <div key={col} />;
          return (
            <div key={col} className="col">
              <div className="letters" style={{ height: BAND.letters }}>
                {letters
                  ? board.problems.map((problem) => (
                      <span key={problem.id}>{problem.label}</span>
                    ))
                  : null}
              </div>
              {tiles.map((row) => {
                const figure = tileFigure(board, row);
                const medal = podium(row);
                return (
                  <div
                    key={row.user_id}
                    className="tile"
                    data-team={row.user_id}
                    data-medal={medal}
                    style={{ height: TILE.h }}
                  >
                    <span className="rank">{placeOf(row) ?? ''}</span>
                    <span className="name">
                      {row.short_name ?? row.display_name}
                    </span>
                    <span className="figure">
                      {figure ? (
                        <>
                          <b>{figure.main}</b>
                          {figure.side !== null ? <i>{figure.side}</i> : null}
                        </>
                      ) : null}
                    </span>
                    <span className="cells">
                      {board.problems.map((problem, j) => (
                        <i
                          key={problem.id}
                          data-cell={cellLook(row.cells[j])}
                        />
                      ))}
                    </span>
                  </div>
                );
              })}
            </div>
          );
        })}
      </div>
      <div className="foot" style={{ height: BAND.foot }}>
        <span className="range">
          {t('studio.slate.tiles.range', {
            from: from + 1,
            to: from + shown.length,
            count: board.rows.length,
          })}
        </span>
        <span className="pages">
          {pages > 1
            ? Array.from({ length: pages }, (_, i) => (
                <i key={i} data-on={i <= page ? '' : undefined} />
              ))
            : null}
        </span>
        <span className="legend">
          {board.problem_results_hidden ? (
            <span>{t('studio.screen.board.resultsHidden')}</span>
          ) : null}
          {legendOf(board).map((look) => (
            <span key={look}>
              <i data-cell={look} />
              {look === 'pending'
                ? board.held_back
                  ? t('studio.slate.tiles.legend.held')
                  : t('studio.slate.tiles.legend.judging')
                : t(`studio.slate.tiles.legend.${look}`)}
            </span>
          ))}
        </span>
      </div>
    </div>
  );
}
