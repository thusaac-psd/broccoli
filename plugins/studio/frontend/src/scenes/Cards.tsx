import { useTranslation } from '@broccoli/web-sdk/i18n';

import { type ClockView, formatClock } from '../clock.ts';
import type { BoardFeed } from '../feed/types.ts';

/** The first solve of problem `label`, as the board marks it. */
export function firstSolveOf(board: BoardFeed, label: string) {
  const column = board.problems.findIndex((problem) => problem.label === label);
  if (column < 0) return null;
  for (const row of board.rows) {
    const cell = row.cells[column];
    if (cell?.status === 'solved' && cell.first_solve) {
      return { row, cell };
    }
  }
  return null;
}

/**
 * A problem's first solve, full screen: the letter on the first-solve fill,
 * the team in large type, so it reads in a phone's portrait player too.
 * Drawn only from the board, so it never names a solve the board holds back.
 */
export function FirstSolveCard({
  board,
  label,
}: {
  board: BoardFeed;
  label: string;
}) {
  const { t } = useTranslation();
  const solve = firstSolveOf(board, label);
  if (!solve) return null;
  const tries = (solve.cell.rejected ?? 0) + 1;
  return (
    <>
      <div className="scrim" />
      <div className="panel fs">
        <div className="letter">{label}</div>
        <div className="body">
          <div className="kicker">
            {solve.cell.solved_minute !== undefined
              ? t('studio.screen.firstSolve.kickerAt', {
                  minute: solve.cell.solved_minute,
                })
              : t('studio.screen.firstSolve.kicker')}
          </div>
          <div className="head">{solve.row.display_name}</div>
          <div className="sub">
            {t('studio.screen.firstSolve.tries', { tries })}
          </div>
        </div>
      </div>
    </>
  );
}

/** The contest paused, full screen: why, in the director's words. */
export function PausedCard({
  reason,
  note,
}: {
  reason: string | null;
  note: string | null;
}) {
  const { t } = useTranslation();
  return (
    <>
      <div className="scrim" />
      <div className="panel fs">
        <div className="letter brand">{t('studio.screen.paused.glyph')}</div>
        <div className="body">
          {reason ? <div className="kicker">{reason}</div> : null}
          <div className="head">{t('studio.screen.paused.head')}</div>
          {note ? <div className="sub">{note}</div> : null}
        </div>
      </div>
    </>
  );
}

/** A name and a role above the bar: an MC, a guest, a setter. */
export function LowerThird({
  name,
  role,
}: {
  name: string;
  role: string | null;
}) {
  return (
    <div className="panel l3">
      <div className="bar-b" />
      <div className="txt" key={`${name}\n${role ?? ''}`}>
        <div className="n">{name}</div>
        {role ? <div className="r">{role}</div> : null}
      </div>
    </div>
  );
}

/** A viewer's danmaku the director took, over any scene: where it comes
    from and who sent it, small, over what they said. Text only. */
export function ChatLine({ name, text }: { name: string; text: string }) {
  const { t } = useTranslation();
  return (
    <div className="panel chat" key={`${name}\n${text}`}>
      <div className="from">
        <span className="src">{t('studio.screen.chat.source')}</span>
        {name ? <span className="name">{name}</span> : null}
      </div>
      <div className="said">{text}</div>
    </div>
  );
}

/** The whole frame, the clock running: while the show is away. */
export function HoldFrame({
  text,
  clock,
}: {
  text: string | null;
  clock: ClockView;
}) {
  const { t } = useTranslation();
  return (
    <div className="hold">
      <div className="h">{text ?? t('studio.screen.hold.head')}</div>
      {clock.state === 'running' || clock.state === 'paused' ? (
        <div className="c">
          {t('studio.screen.bar.left')} {formatClock(clock.leftMs)}
        </div>
      ) : null}
    </div>
  );
}

/** The broadcast's mark over a replay, at the top of the big slot. */
export function ReplayMark() {
  const { t } = useTranslation();
  return (
    <div className="replay-mark" data-testid="replay-mark">
      {t('studio.screen.replay.mark')}
    </div>
  );
}
