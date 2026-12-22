import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Faces, Swap } from '@broccoli/web-sdk/motion';

import { ceremonyBoard, stageLine, tierLook } from '../ceremony.ts';
import type { CeremonyFeed } from '../feed/types.ts';
import { Board } from './Board.tsx';

/**
 * The awards ceremony as revealed on stage: the board around the team the
 * presenter is on, the cell about to open outlined, and beside it what the
 * last press showed. An award fills the frame as a card. Drawn only from
 * the ceremony feed, so it never shows a result before the presenter does.
 */
export function Ceremony({ feed }: { feed: CeremonyFeed }) {
  const { t } = useTranslation();
  const board = ceremonyBoard(feed);
  const focus = feed.focus;
  const line = stageLine(feed);
  const armed =
    focus?.moment === 'armed' && focus.problem !== undefined
      ? { userId: focus.user_id, problem: focus.problem }
      : null;
  return (
    <>
      <Board board={board} around={focus?.user_id} armed={armed} />
      <Faces
        id={line && line.kind !== 'awarded' ? 'stage' : null}
        className="layer"
      >
        {line && line.kind !== 'awarded' ? (
          <div className="panel stage" data-moment={line.kind}>
            <div className="kicker">
              <Swap
                value={
                  line.kind === 'placed'
                    ? t('studio.screen.ceremony.placed', { rank: line.rank })
                    : t(`studio.screen.ceremony.${line.kind}`, {
                        label: line.label,
                      })
                }
              />
            </div>
            <div className="head">
              <Swap value={line.row.display_name} />
            </div>
          </div>
        ) : null}
      </Faces>
      <Faces
        id={
          line?.kind === 'awarded'
            ? `award:${line.rank}:${line.row.user_id}`
            : null
        }
        className="layer"
      >
        {line?.kind === 'awarded' ? (
          <>
            <div className="scrim" />
            <div className="panel fs award" data-tier={tierLook(line.tier)}>
              <div className="letter">{line.rank}</div>
              <div className="body">
                <div className="kicker">{t(line.labelKey)}</div>
                <div className="head">{line.row.display_name}</div>
                {line.row.solved !== undefined ? (
                  <div className="sub">
                    {t('studio.screen.ceremony.citation', {
                      solved: line.row.solved,
                      penalty: line.row.penalty_minutes ?? 0,
                    })}
                  </div>
                ) : null}
              </div>
            </div>
          </>
        ) : null}
      </Faces>
    </>
  );
}
