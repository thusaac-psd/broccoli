import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { Lock, X } from 'lucide-react';
import { useState } from 'react';

import { balloonKeys, useBalloonsApi } from '../lib/api';
import { itemOf } from '../lib/board';
import type { Board, Item, Problem, TeamView } from '../types';
import {
  Count,
  PagedRows,
  searchable,
  SearchBox,
  Segmented,
  useListState,
} from './List';
import { TeamRow, Wait } from './Rows';

/** How often a list asks for news: balloons wait seconds, not minutes. */
export const LIST_POLL_MS = 4_000;

interface Props {
  board: Board;
  room: string;
  problems: Map<number, Problem>;
  now: number;
  busy: boolean;
  /** Takes the balloons; resolves once the server answered. */
  take: (items: Item[]) => Promise<void>;
}

/**
 * The balloons waiting for a runner, longest wait first. A runner ticks the
 * teams they can carry in one trip and takes them together.
 */
export function QueueView({ board, room, problems, now, busy, take }: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  const api = useBalloonsApi(board.contest.id);
  const [view, setView] = useState<TeamView>('queue');
  const shown = board.counts.held > 0 ? view : 'queue';
  const list = useListState(`${room}|${shown}`);
  const params = { room, q: list.q, page: list.page };
  const query = useQuery({
    queryKey: balloonKeys.teams(board.contest.id, shown, params),
    queryFn: () => api.teams(shown, params),
    refetchInterval: pollInterval(LIST_POLL_MS),
    placeholderData: keepPreviousData,
  });

  // Ticked teams, with the balloons they had when ticked.
  const [picked, setPicked] = useState<Map<number, Item[]>>(new Map());
  const [pickedRoom, setPickedRoom] = useState(room);
  if (pickedRoom !== room) {
    setPickedRoom(room);
    setPicked(new Map());
  }
  const toggle = (userId: number, items: Item[]) =>
    setPicked((current) => {
      const next = new Map(current);
      if (next.has(userId)) next.delete(userId);
      else next.set(userId, items);
      return next;
    });
  // A ticked team on this page brings whatever it is owed now.
  const current = new Map(
    (query.data?.data ?? []).map((c) => [c.user_id, c.balloons.map(itemOf)]),
  );
  const pickedItems = [...picked.entries()].flatMap(
    ([userId, items]) => current.get(userId) ?? items,
  );

  const takePicked = async () => {
    const items = pickedItems;
    setPicked(new Map());
    await take(items);
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        {searchable(
          shown === 'queue' ? board.counts.waiting_teams : board.counts.held,
          list.text,
        ) && <SearchBox value={list.text} onChange={list.setText} />}
        {board.counts.held > 0 && (
          <Segmented
            label={t('balloons.queue.views')}
            value={shown}
            onChange={setView}
            options={[
              {
                value: 'queue',
                label: (
                  <>
                    {t('balloons.queue.waiting')}
                    <Count count={board.counts.waiting} />
                  </>
                ),
              },
              {
                value: 'held',
                label: (
                  <>
                    <Lock className="h-3.5 w-3.5" aria-hidden />
                    {t('balloons.queue.held')}
                    <Count count={board.counts.held} />
                  </>
                ),
              },
            ]}
          />
        )}
      </div>

      {shown === 'held' && board.hold_from !== null && (
        <p className="text-xs text-muted-foreground">
          {t('balloons.held.hint', {
            time: format.time(board.hold_from * 1000),
          })}
        </p>
      )}

      <PagedRows
        query={query}
        onPageChange={list.setPage}
        empty={
          list.q
            ? t('balloons.search.noMatch', { query: list.q })
            : shown === 'held'
              ? t('balloons.held.empty')
              : t('balloons.queue.empty')
        }
      >
        {(card) => {
          const items = card.balloons.map(itemOf);
          return (
            <TeamRow
              key={card.user_id}
              team={card.team}
              balloons={card.balloons}
              has={card.has}
              problems={problems}
              room={room === ''}
              selected={picked.has(card.user_id)}
              onToggle={
                shown === 'queue'
                  ? () => toggle(card.user_id, items)
                  : undefined
              }
              end={
                shown === 'queue' ? (
                  <Wait since={card.oldest} now={now} />
                ) : (
                  <Lock
                    className="h-4 w-4 shrink-0 text-muted-foreground"
                    aria-label={t('balloons.queue.held')}
                  />
                )
              }
            />
          );
        }}
      </PagedRows>

      {picked.size > 0 && shown === 'queue' && (
        <div className="sticky bottom-3 z-10 flex items-center gap-2 rounded-xl border bg-background p-2 shadow-lg">
          <Button
            variant="ghost"
            size="icon"
            className="h-10 w-10 shrink-0"
            aria-label={t('balloons.queue.clear')}
            onClick={() => setPicked(new Map())}
          >
            <X className="h-4 w-4" aria-hidden />
          </Button>
          <p className="min-w-0 flex-1 truncate text-sm">
            {t('balloons.queue.picked', {
              teams: picked.size,
              balloons: pickedItems.length,
            })}
          </p>
          <Button
            className="h-10 px-6 text-base"
            disabled={busy}
            onClick={() => void takePicked()}
          >
            {t('balloons.action.take')}
          </Button>
        </div>
      )}
    </div>
  );
}
