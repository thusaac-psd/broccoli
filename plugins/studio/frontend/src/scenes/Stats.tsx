import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Swap } from '@broccoli/web-sdk/motion';

import type { BoardFeed } from '../feed/types.ts';
import { hidesResults } from '../standing.ts';
import { problemStats, unsolvedSays } from '../stats.ts';

/** The height the table's rows share: the frame less its head and the bar. */
const ROWS_PX = 1080 - 48 - 48 - (64 + 24 + 48);
const ROW_PX = 64;
/** Below this a row's type steps down a size to stay on one line. */
const ROW_DENSE_PX = 40;
/** The least a row shrinks to; past it the table shows a window of rows. */
const ROW_MIN_PX = 24;
/** The most rows the table shows at once. */
const MOST_ROWS = Math.floor(ROWS_PX / ROW_MIN_PX);

/**
 * Solved and tried per problem, with who solved each first: 1280 wide where
 * the board stands, so a cut between the two keeps the frame. Each row's
 * bar splits the teams on the board into solved, partly scored, held and
 * rejected, from the public board alone. `problem` marks the one the MC is
 * talking about. Rows shrink to fit every problem; a set too long even for
 * the smallest rows shows the window around the marked problem. A contest
 * that hides its problems' results shows none.
 */
export function Stats({
  board,
  problem,
  ended = false,
}: {
  board: BoardFeed;
  problem?: string;
  /** The contest is over: a problem nobody solved stays unsolved, once
      every result shows. */
  ended?: boolean;
}) {
  const { t } = useTranslation();
  // Nothing to count: the scene says so rather than drawing zeros.
  if (hidesResults(board)) {
    return (
      <div className="panel stats">
        <div className="withheld">
          {board.full
            ? t('studio.screen.board.resultsHidden')
            : t('studio.screen.board.standingsHidden')}
        </div>
      </div>
    );
  }
  const all = problemStats(board);
  const marked = Math.max(
    0,
    all.findIndex((line) => line.label === problem),
  );
  const from = Math.max(
    0,
    Math.min(marked - Math.floor(MOST_ROWS / 2), all.length - MOST_ROWS),
  );
  const lines = all.slice(from, from + MOST_ROWS);
  const rowPx = Math.max(
    ROW_MIN_PX,
    Math.min(ROW_PX, Math.floor(ROWS_PX / Math.max(1, lines.length))),
  );
  const share = (count: number, teams: number) =>
    `${teams > 0 ? (count / teams) * 100 : 0}%`;

  return (
    <div className={rowPx < ROW_DENSE_PX ? 'panel stats dense' : 'panel stats'}>
      <div className="head">
        <div>{t('studio.screen.stats.problem')}</div>
        <div>{t('studio.screen.stats.solved')}</div>
        <div>{t('studio.screen.stats.tried')}</div>
        <div className="t">
          {t('studio.screen.stats.share')}
          {board.held_back ? (
            <span className="frozen">{t('studio.screen.board.held')}</span>
          ) : null}
        </div>
        <div className="t">{t('studio.screen.stats.first')}</div>
      </div>
      {lines.map((line, i) => (
        <div
          key={line.id}
          className={[
            'row',
            i % 2 === 0 ? 'odd' : '',
            line.label === problem ? 'featured' : '',
          ].join(' ')}
          style={{ height: rowPx }}
        >
          <div className="lbl">
            <span className="cell">{line.label}</span>
          </div>
          <div className="num">
            <Swap value={line.solved} />
          </div>
          <div className="num dim">
            <Swap value={line.tried} />
          </div>
          <div className="share">
            <i
              className="ok"
              style={{ width: share(line.solved, line.teams) }}
            />
            <i
              className="part"
              style={{ width: share(line.partial, line.teams) }}
            />
            <i
              className="wait"
              style={{ width: share(line.pending, line.teams) }}
            />
            <i
              className="no"
              style={{ width: share(line.rejected, line.teams) }}
            />
          </div>
          <div className="first">
            <Swap
              value={
                line.first
                  ? [
                      line.first.row.display_name,
                      line.first.minute !== undefined
                        ? t('studio.screen.team.minute', {
                            minute: line.first.minute,
                          })
                        : '',
                    ].join('\n')
                  : line.solved === 0
                    ? t(
                        `studio.screen.stats.${unsolvedSays(line, {
                          heldBack: board.held_back,
                          ended,
                        })}`,
                      )
                    : null
              }
              render={(text) => {
                const [who, at] = text.split('\n');
                return line.first ? (
                  <>
                    <span className="who">{who}</span>
                    {at ? <span className="at">{at}</span> : null}
                  </>
                ) : (
                  <span className="none">{text}</span>
                );
              }}
            />
          </div>
        </div>
      ))}
    </div>
  );
}
