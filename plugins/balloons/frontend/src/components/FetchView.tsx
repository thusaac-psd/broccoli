import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';

import { balloonKeys, useBalloonsApi } from '../lib/api';
import { itemOf } from '../lib/board';
import type { Board, Item, Line, Problem } from '../types';
import { PagedRows, searchable, SearchBox, useBalloonList } from './List';
import { LineRow, rowLabel } from './Rows';

interface Props {
  board: Board;
  problems: Map<number, Problem>;
  busy: boolean;
  retrieved: (items: Item[]) => void;
}

/**
 * Balloons a rejudge took away after a runner took or delivered them: a
 * runner collects each from the team.
 */
export function FetchView({ board, problems, busy, retrieved }: Props) {
  const { t } = useTranslation();
  const api = useBalloonsApi(board.contest.id);
  const list = useBalloonList(
    board.contest.id,
    balloonKeys.lines(board.contest.id, 'fetch'),
    (p) => api.lines('fetch', { room: '', ...p }),
  );

  // A balloon never handed over is still with its runner, not the team.
  const fetchMeta = (line: Line) => {
    const runner =
      line.runner_id === board.me
        ? t('balloons.desk.you')
        : (line.runner_name ?? '');
    if (line.delivered_at === null) {
      return t('balloons.fetch.notDelivered', { runner });
    }
    return t('balloons.fetch.deliveredBy', { runner });
  };

  return (
    <div className="flex flex-col gap-3">
      <p className="text-xs text-muted-foreground">
        {t('balloons.fetch.hint')}
      </p>
      {searchable(board.counts.fetch, list.search) && (
        <SearchBox value={list.search} onChange={list.setSearch} />
      )}
      <PagedRows
        list={list}
        empty={
          list.search.trim()
            ? t('balloons.search.noMatch', { query: list.search.trim() })
            : t('balloons.fetch.empty')
        }
      >
        {(line) => (
          <LineRow
            key={`${line.user_id}-${line.problem_id}`}
            team={line.team}
            problem={problems.get(line.problem_id)}
            meta={fetchMeta(line)}
            end={
              <Button
                size="sm"
                variant="outline"
                className="h-9"
                disabled={busy}
                aria-label={t('balloons.row.action', {
                  action: t('balloons.action.retrieved'),
                  row: rowLabel(t, line.team),
                })}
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
