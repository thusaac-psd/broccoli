import { useTranslation } from '@broccoli/web-sdk/i18n';

import type { BoardFeed } from '../feed/types.ts';
import { problemStats } from '../stats.ts';

/** The height the table's rows share: the frame less its head and the bar. */
const ROWS_PX = 1080 - 48 - 48 - (64 + 24 + 48);
const ROW_PX = 64;
/** The least a row shrinks to with many problems: one line of 28 px type. */
const ROW_MIN_PX = 40;

/**
 * Solved and tried per problem, with who solved each first: 1280 wide where
 * the board stands, so a cut between the two keeps the frame. Each row's
 * bar splits the teams on the board into solved, partly scored, held and
 * rejected, from the public board alone. `problem` marks the one the MC is
 * talking about.
 */
export function Stats({
  board,
  problem,
}: {
  board: BoardFeed;
  problem?: string;
}) {
  const { t } = useTranslation();
  const lines = problemStats(board);
  const rowPx = Math.max(
    ROW_MIN_PX,
    Math.min(ROW_PX, Math.floor(ROWS_PX / Math.max(1, lines.length))),
  );
  const share = (count: number, teams: number) =>
    `${teams > 0 ? (count / teams) * 100 : 0}%`;

  return (
    <div className="panel stats">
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
          <div className="num">{line.solved}</div>
          <div className="num dim">{line.tried}</div>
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
            {line.first ? (
              <>
                <span className="who">{line.first.row.display_name}</span>
                {line.first.minute !== undefined ? (
                  <span className="at">
                    {t('studio.screen.team.minute', {
                      minute: line.first.minute,
                    })}
                  </span>
                ) : null}
              </>
            ) : line.solved === 0 ? (
              <span className="none">{t('studio.screen.stats.unsolved')}</span>
            ) : null}
          </div>
        </div>
      ))}
    </div>
  );
}
