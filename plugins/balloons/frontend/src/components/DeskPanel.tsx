import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, useConfirmDialog } from '@broccoli/web-sdk/ui';
import { Check, RotateCcw, Undo2 } from 'lucide-react';
import { useState } from 'react';

import { balloonKeys, useBalloonsApi } from '../lib/api';
import { itemOf, minutesSince } from '../lib/board';
import type { Board, Item, Line, LineView, Move, Problem } from '../types';
import {
  Count,
  PagedRows,
  searchable,
  SearchBox,
  Segmented,
  useBalloonList,
} from './List';
import { LineRow, rowLabel } from './Rows';

/** Minutes a runner may hold a balloon before the desk is told. */
const STALE_CLAIM_MINUTES = 10;

interface Props {
  board: Board;
  problems: Map<number, Problem>;
  now: number;
  busy: boolean;
  move: (
    kind: Move,
    items: Item[],
    options?: { force?: boolean },
  ) => Promise<void>;
}

/**
 * The balloon desk: every balloon out with a runner, the longest out first,
 * or what was handed over, newest first. A stuck claim or a wrong tap is
 * fixed from here.
 */
export function DeskPanel({ board, problems, now, busy, move }: Props) {
  const { t } = useTranslation();
  const api = useBalloonsApi(board.contest.id);
  const [confirm, confirmDialog] = useConfirmDialog();
  const [view, setView] = useState<Exclude<LineView, 'fetch'>>('out');
  const list = useBalloonList(
    board.contest.id,
    balloonKeys.lines(board.contest.id, view),
    (p) => api.lines(view, { room: '', ...p }),
    view,
  );

  const runner = (line: Line) =>
    line.runner_id === board.me
      ? t('balloons.desk.you')
      : (line.runner_name ?? '');

  const putBack = (line: Line) =>
    line.runner_id === board.me
      ? void move('release', [itemOf(line)])
      : confirm({
          title: t('balloons.desk.putBackTitle', { runner: runner(line) }),
          confirmLabel: t('balloons.action.putBack'),
          onConfirm: () => move('release', [itemOf(line)], { force: true }),
        });

  const markDelivered = (line: Line) =>
    line.runner_id === board.me
      ? void move('deliver', [itemOf(line)])
      : confirm({
          title: t('balloons.desk.deliverTitle', { runner: runner(line) }),
          confirmLabel: t('balloons.action.markDelivered'),
          onConfirm: () => move('deliver', [itemOf(line)], { force: true }),
        });

  const undo = (line: Line) =>
    line.runner_id === board.me
      ? void move('undeliver', [itemOf(line)])
      : confirm({
          title: t('balloons.desk.undoTitle', { runner: runner(line) }),
          confirmLabel: t('balloons.action.undo'),
          onConfirm: () => move('undeliver', [itemOf(line)]),
        });

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        {searchable(
          view === 'out' ? board.counts.out : board.counts.delivered,
          list.search,
        ) && (
          <SearchBox
            value={list.search}
            onChange={list.setSearch}
            placeholder={t('balloons.desk.search')}
          />
        )}
        <Segmented
          label={t('balloons.desk.views')}
          value={view}
          onChange={setView}
          options={[
            {
              value: 'out',
              label: (
                <>
                  {t('balloons.desk.out')}
                  <Count count={board.counts.out} />
                </>
              ),
            },
            {
              value: 'delivered',
              label: (
                <>
                  {t('balloons.desk.delivered')}
                  <Count count={board.counts.delivered} />
                </>
              ),
            },
          ]}
        />
      </div>
      <PagedRows
        list={list}
        empty={
          list.search.trim()
            ? t('balloons.search.noMatch', { query: list.search.trim() })
            : view === 'out'
              ? t('balloons.desk.outEmpty')
              : t('balloons.desk.deliveredEmpty')
        }
      >
        {(line) => {
          const key = `${line.user_id}-${line.problem_id}`;
          const problem = problems.get(line.problem_id) ?? null;
          if (view === 'delivered') {
            return (
              <LineRow
                key={key}
                team={line.team}
                problem={problem}
                first={line.first_solve}
                meta={t('balloons.desk.deliveredBy', {
                  runner: runner(line),
                  minutes: String(minutesSince(line.delivered_at, now)),
                })}
                end={
                  <Button
                    size="sm"
                    variant="ghost"
                    className="h-9"
                    disabled={busy}
                    aria-label={t('balloons.row.action', {
                      action: t('balloons.action.undo'),
                      row: rowLabel(t, line.team),
                    })}
                    onClick={() => undo(line)}
                  >
                    <Undo2 className="mr-1 h-4 w-4" aria-hidden />
                    {t('balloons.action.undo')}
                  </Button>
                }
              />
            );
          }
          const minutes = minutesSince(line.claimed_at, now);
          return (
            <LineRow
              key={key}
              team={line.team}
              problem={problem}
              first={line.first_solve}
              alert={minutes >= STALE_CLAIM_MINUTES}
              meta={t('balloons.desk.outWith', {
                runner: runner(line),
                minutes: String(minutes),
              })}
              end={
                <>
                  <Button
                    size="icon"
                    variant="ghost"
                    className="h-9 w-9"
                    disabled={busy}
                    aria-label={t('balloons.row.action', {
                      action: t('balloons.action.putBack'),
                      row: rowLabel(t, line.team),
                    })}
                    title={t('balloons.action.putBack')}
                    onClick={() => putBack(line)}
                  >
                    <RotateCcw className="h-4 w-4" aria-hidden />
                  </Button>
                  <Button
                    size="icon"
                    variant="ghost"
                    className="h-9 w-9"
                    disabled={busy}
                    aria-label={t('balloons.row.action', {
                      action: t('balloons.action.markDelivered'),
                      row: rowLabel(t, line.team),
                    })}
                    title={t('balloons.action.markDelivered')}
                    onClick={() => markDelivered(line)}
                  >
                    <Check className="h-4 w-4" aria-hidden />
                  </Button>
                </>
              }
            />
          );
        }}
      </PagedRows>
      {confirmDialog}
    </div>
  );
}
