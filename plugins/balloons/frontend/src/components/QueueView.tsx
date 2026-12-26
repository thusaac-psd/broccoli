import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { Lock, X } from 'lucide-react';
import { useState } from 'react';

import { usePersistentState } from '../hooks/usePersistentState';
import { balloonKeys, useBalloonsApi } from '../lib/api';
import { itemOf } from '../lib/board';
import type { Board, Item, Problem, QueueSort } from '../types';
import {
  PagedRows,
  searchable,
  SearchBox,
  Segmented,
  useBalloonList,
} from './List';
import { TeamRow, Wait } from './Rows';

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
 * The balloons waiting for a runner, longest wait first or seat by seat. A runner ticks the
 * teams they can carry in one trip and takes them together.
 */
export function QueueView({ board, room, problems, now, busy, take }: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  const api = useBalloonsApi(board.contest.id);
  const [sort, setSort] = usePersistentState<QueueSort>(
    `balloons.sort.${board.contest.id}`,
    'wait',
    (v): v is QueueSort => v === 'wait' || v === 'seat',
  );
  const list = useBalloonList(
    board.contest.id,
    balloonKeys.teams(board.contest.id, 'queue', room, sort),
    (p) => api.teams('queue', { room, ...p }, sort),
    `${sort}:${room}`,
  );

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
    list.data.map((c) => [c.user_id, c.balloons.map(itemOf)]),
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
        {searchable(board.counts.waiting_teams, list.search) && (
          <SearchBox value={list.search} onChange={list.setSearch} />
        )}
        {board.counts.waiting_teams > 1 && (
          <Segmented
            label={t('balloons.queue.sort')}
            value={sort}
            onChange={setSort}
            options={[
              { value: 'wait', label: t('balloons.queue.byWait') },
              { value: 'seat', label: t('balloons.queue.bySeat') },
            ]}
          />
        )}
      </div>

      {board.counts.held > 0 && board.hold_from !== null && (
        <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
          <Lock className="h-3.5 w-3.5 shrink-0" aria-hidden />
          {t('balloons.queue.held', {
            count: board.counts.held,
            time: format.time(board.hold_from * 1000),
          })}
        </p>
      )}

      <PagedRows
        list={list}
        empty={
          list.search.trim()
            ? t('balloons.search.noMatch', { query: list.search.trim() })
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
              onToggle={() => toggle(card.user_id, items)}
              end={<Wait since={card.oldest} now={now} />}
            />
          );
        }}
      </PagedRows>

      {picked.size > 0 && (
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
