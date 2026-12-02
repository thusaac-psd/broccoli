import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { keepPreviousData, useQuery } from '@tanstack/react-query';

import { balloonKeys, useBalloonsApi } from '../lib/api';
import { itemOf } from '../lib/board';
import type { Board, Item, Problem } from '../types';
import { PagedRows, searchable, SearchBox, useListState } from './List';
import { LIST_POLL_MS } from './QueueView';
import { LineRow } from './Rows';

interface Props {
  board: Board;
  room: string;
  problems: Map<number, Problem>;
  busy: boolean;
  retrieved: (items: Item[]) => void;
}

/**
 * Balloons a rejudge took away after a runner took or delivered them: a
 * runner collects each from the team.
 */
export function FetchView({ board, room, problems, busy, retrieved }: Props) {
  const { t } = useTranslation();
  const api = useBalloonsApi(board.contest.id);
  const list = useListState(room);
  const params = { room, q: list.q, page: list.page };
  const query = useQuery({
    queryKey: balloonKeys.lines(board.contest.id, 'fetch', params),
    queryFn: () => api.lines('fetch', params),
    refetchInterval: pollInterval(LIST_POLL_MS),
    placeholderData: keepPreviousData,
  });

  return (
    <div className="flex flex-col gap-3">
      <p className="text-xs text-muted-foreground">
        {t('balloons.fetch.hint')}
      </p>
      {searchable(board.counts.fetch, list.text) && (
        <SearchBox value={list.text} onChange={list.setText} />
      )}
      <PagedRows
        query={query}
        onPageChange={list.setPage}
        empty={
          list.q
            ? t('balloons.search.noMatch', { query: list.q })
            : t('balloons.fetch.empty')
        }
      >
        {(line) => (
          <LineRow
            key={`${line.user_id}-${line.problem_id}`}
            team={line.team}
            problem={problems.get(line.problem_id)}
            meta={
              line.runner_name
                ? t('balloons.fetch.lastWith', { runner: line.runner_name })
                : null
            }
            end={
              <Button
                size="sm"
                variant="outline"
                className="h-9"
                disabled={busy}
                onClick={() => retrieved([itemOf(line)])}
              >
                {t('balloons.action.retrieved')}
              </Button>
            }
          />
        )}
      </PagedRows>
    </div>
  );
}
