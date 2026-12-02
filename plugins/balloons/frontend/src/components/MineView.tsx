import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { Check, Undo2 } from 'lucide-react';

import { balloonKeys, useBalloonsApi } from '../lib/api';
import { itemOf } from '../lib/board';
import type { Board, Problem, TeamCard } from '../types';
import { BalloonDot } from './BalloonChip';
import { PagedRows, searchable, SearchBox, useListState } from './List';
import { LIST_POLL_MS } from './QueueView';
import { TeamRow } from './Rows';

interface Props {
  board: Board;
  problems: Map<number, Problem>;
  busy: boolean;
  deliver: (card: TeamCard) => void;
  giveBack: (card: TeamCard) => void;
}

/**
 * What the runner carries, in the order they walk it: what to pick up at
 * the desk first, then one line per seat with Delivered at hand.
 */
export function MineView({ board, problems, busy, deliver, giveBack }: Props) {
  const { t } = useTranslation();
  const api = useBalloonsApi(board.contest.id);
  const list = useListState('');
  const params = { room: '', q: list.q, page: list.page };
  const query = useQuery({
    queryKey: balloonKeys.teams(board.contest.id, 'mine', params),
    queryFn: () => api.teams('mine', params),
    refetchInterval: pollInterval(LIST_POLL_MS),
    placeholderData: keepPreviousData,
  });

  return (
    <div className="flex flex-col gap-3">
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
              <span key={problem_id} className="flex items-center gap-1">
                <BalloonDot problem={problem} />
                <span className="text-base font-semibold tabular-nums">
                  ×{count}
                </span>
              </span>
            );
          })}
        </section>
      )}
      {searchable(board.counts.mine, list.text) && (
        <SearchBox value={list.text} onChange={list.setText} />
      )}
      <PagedRows
        query={query}
        onPageChange={list.setPage}
        empty={
          list.q
            ? t('balloons.search.noMatch', { query: list.q })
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
              <div className="flex shrink-0 items-center gap-1">
                <Button
                  variant="ghost"
                  size="icon"
                  className="h-10 w-10"
                  disabled={busy}
                  aria-label={t('balloons.action.giveBack')}
                  title={t('balloons.action.giveBack')}
                  onClick={() => giveBack(card)}
                >
                  <Undo2 className="h-4 w-4" aria-hidden />
                </Button>
                <Button
                  className="h-10 bg-emerald-600 px-3 text-white hover:bg-emerald-700"
                  disabled={busy}
                  aria-label={t('balloons.action.delivered')}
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
