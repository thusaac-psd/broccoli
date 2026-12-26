import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { AlertTriangle, Check, Undo2 } from 'lucide-react';

import { balloonKeys, useBalloonsApi } from '../lib/api';
import { itemOf } from '../lib/board';
import type { Board, Problem, TeamCard } from '../types';
import { BalloonDot, useColorName } from './BalloonChip';
import { PagedRows, searchable, SearchBox, useBalloonList } from './List';
import { rowLabel, TeamRow } from './Rows';

interface Props {
  board: Board;
  problems: Map<number, Problem>;
  busy: boolean;
  /** Opens the list of balloons to fetch back. */
  openFetch: () => void;
  deliver: (card: TeamCard) => void;
  giveBack: (card: TeamCard) => void;
}

/**
 * What the runner carries, in the order they walk it: what to pick up at
 * the desk first, then one line per seat with Delivered at hand.
 */
export function MineView({
  board,
  problems,
  busy,
  openFetch,
  deliver,
  giveBack,
}: Props) {
  const { t } = useTranslation();
  const colorName = useColorName();
  const api = useBalloonsApi(board.contest.id);
  const list = useBalloonList(
    board.contest.id,
    balloonKeys.teams(board.contest.id, 'mine'),
    (p) => api.teams('mine', { room: '', ...p }),
  );

  return (
    <div className="flex flex-col gap-3">
      {board.counts.mine_revoked > 0 && (
        <button
          type="button"
          role="status"
          onClick={openFetch}
          className="flex items-start gap-2 rounded-lg border border-red-300 bg-red-50 px-3 py-2 text-left text-sm text-red-900 dark:border-red-900 dark:bg-red-950/40 dark:text-red-200"
        >
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
          {t('balloons.mine.revoked', { count: board.counts.mine_revoked })}
        </button>
      )}
      {board.pickup.length > 0 && (
        <section
          aria-label={t('balloons.mine.pickup')}
          className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg border bg-card px-3 py-2"
        >
          <span className="text-xs font-medium text-muted-foreground">
            {t('balloons.mine.pickup')}
          </span>
          {board.pickup.map(({ problem_id, count }) => {
            const problem = problems.get(problem_id);
            if (!problem) return null;
            return (
              <span key={problem_id} className="flex items-center gap-1.5">
                <BalloonDot problem={problem} />
                <span className="text-sm">{colorName(problem)}</span>
                <span className="text-base font-semibold tabular-nums">
                  ×{count}
                </span>
              </span>
            );
          })}
        </section>
      )}
      {searchable(board.counts.mine, list.search) && (
        <SearchBox value={list.search} onChange={list.setSearch} />
      )}
      <PagedRows
        list={list}
        empty={
          list.search.trim()
            ? t('balloons.search.noMatch', { query: list.search.trim() })
            : t('balloons.mine.empty')
        }
      >
        {(card) => (
          <TeamRow
            key={card.user_id}
            team={card.team}
            balloons={card.balloons}
            has={card.has}
            problems={problems}
            room
            end={
              <div className="flex shrink-0 items-center gap-4">
                <Button
                  variant="ghost"
                  size="icon"
                  className="h-10 w-10"
                  disabled={busy}
                  aria-label={t('balloons.row.action', {
                    action: t('balloons.action.giveBack'),
                    row: rowLabel(t, card.team),
                  })}
                  title={t('balloons.action.giveBack')}
                  onClick={() => giveBack(card)}
                >
                  <Undo2 className="h-4 w-4" aria-hidden />
                </Button>
                <Button
                  className="h-10 bg-emerald-600 px-3 text-white hover:bg-emerald-700"
                  disabled={busy}
                  aria-label={t('balloons.row.action', {
                    action: t('balloons.action.delivered'),
                    row: rowLabel(t, card.team),
                  })}
                  onClick={() => deliver(card)}
                >
                  <Check className="h-5 w-5" aria-hidden />
                  <span className="ml-1 hidden sm:inline">
                    {t('balloons.action.delivered')}
                  </span>
                </Button>
              </div>
            }
          />
        )}
      </PagedRows>
    </div>
  );
}

/** The balloons of `card` as a move names them. */
export const itemsOf = (card: TeamCard) => card.balloons.map(itemOf);
