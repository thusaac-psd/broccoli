import { useServerNow } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  EmptyState,
  QueryView,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  toast,
} from '@broccoli/web-sdk/ui';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { useEffect, useMemo } from 'react';
import { useLocation } from 'react-router';

import { DeskPanel } from './components/DeskPanel';
import { FetchView } from './components/FetchView';
import { Count } from './components/List';
import { itemsOf, MineView } from './components/MineView';
import { QueueView } from './components/QueueView';
import { SetupPanel } from './components/SetupPanel';
import { useMoves } from './hooks/useMoves';
import { usePersistentState } from './hooks/usePersistentState';
import { balloonKeys, useBalloonsApi } from './lib/api';
import { contestIdOf } from './lib/contest-route';
import type { Board, Item, TeamCard } from './types';

/** How often the counts ask for news: balloons wait seconds, not minutes. */
const BOARD_POLL_MS = 4_000;

const ALL_ROOMS = '__all__';

type Tab = 'queue' | 'mine' | 'fetch' | 'desk' | 'setup';

export function BalloonsPage() {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const contestId = contestIdOf(pathname);
  if (contestId === null) {
    return (
      <EmptyState className="p-8">{t('balloons.page.noContest')}</EmptyState>
    );
  }
  return <BalloonsBoard key={contestId} contestId={contestId} />;
}

function BalloonsBoard({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const api = useBalloonsApi(contestId);
  const [roomChoice, setRoom] = usePersistentState<string>(
    `balloons.room.${contestId}`,
    ALL_ROOMS,
    (v): v is string => typeof v === 'string',
  );
  const room = roomChoice === ALL_ROOMS ? '' : roomChoice;
  const query = useQuery({
    queryKey: balloonKeys.board(contestId, room),
    queryFn: () => api.board(room),
    refetchInterval: pollInterval(BOARD_POLL_MS),
    placeholderData: keepPreviousData,
  });
  // A room remembered from an earlier seat plan that no longer exists.
  const rooms = query.data?.rooms;
  useEffect(() => {
    if (rooms && room !== '' && !rooms.includes(room)) setRoom(ALL_ROOMS);
  }, [rooms, room, setRoom]);

  return (
    <div className="mx-auto flex w-full max-w-4xl flex-col gap-3 px-3 py-3 md:px-6 md:py-5">
      <QueryView query={query} failure={t('balloons.page.loadFailed')}>
        {(board) => (
          <BoardView
            board={board}
            room={board.rooms.includes(room) ? room : ''}
            setRoom={(r) => setRoom(r === '' ? ALL_ROOMS : r)}
          />
        )}
      </QueryView>
    </div>
  );
}

function BoardView({
  board,
  room,
  setRoom,
}: {
  board: Board;
  room: string;
  setRoom: (room: string) => void;
}) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const isManager = user?.permissions?.includes(CONTEST_MANAGE) ?? false;
  const contestId = board.contest.id;
  const me = board.me;
  const { move, busy } = useMoves(contestId, me);
  // Ages tick with the server's clock, not the page's.
  const now = useServerNow(15_000) / 1000;
  const counts = board.counts;

  const [tabChoice, setTab] = usePersistentState<Tab>(
    `balloons.tab.${contestId}`,
    'queue',
    (v): v is Tab =>
      v === 'queue' ||
      v === 'mine' ||
      v === 'fetch' ||
      v === 'desk' ||
      (v === 'setup' && isManager),
  );
  // Fetching back is a tab only while there is something to fetch; once it
  // empties the queue is shown, and stays chosen when fetching comes back.
  const fetchGone = tabChoice === 'fetch' && counts.fetch === 0;
  const tab = fetchGone ? 'queue' : tabChoice;
  useEffect(() => {
    if (fetchGone) setTab('queue');
  }, [fetchGone, setTab]);

  const problems = useMemo(
    () => new Map(board.problems.map((p) => [p.problem_id, p])),
    [board.problems],
  );
  const needsSetup =
    !board.settings.enabled || board.problems.some((p) => !p.color);

  const take = (items: Item[]) =>
    move('claim', items, {
      onDone: (outcomes) => {
        if (outcomes.some((o) => o.state === 'claimed' && o.runner_id === me))
          setTab('mine');
      },
    });

  const deliver = (card: TeamCard) => {
    void move('deliver', itemsOf(card), {
      onDone: (outcomes) => {
        // Undo only what this tap delivered, not what another runner did.
        const mine = outcomes
          .filter((o) => o.state === 'delivered' && o.runner_id === me)
          .map(({ user_id, problem_id }) => ({ user_id, problem_id }));
        if (mine.length === 0) return;
        toast.success(
          t('balloons.toast.delivered', {
            seat: card.team?.seat ?? card.team?.display_name ?? '',
          }),
          {
            action: {
              label: t('balloons.action.undo'),
              onClick: () => void move('undeliver', mine),
            },
          },
        );
      },
    });
  };

  return (
    <>
      <header className="flex items-center justify-between gap-3">
        <h1 className="truncate text-xl font-semibold tracking-tight">
          {t('balloons.page.title')}
        </h1>
        {(board.rooms.length > 1 || room !== '') && (
          <Select
            value={room === '' ? ALL_ROOMS : room}
            onValueChange={(v) => setRoom(v === ALL_ROOMS ? '' : v)}
          >
            <SelectTrigger
              className="h-10 w-40"
              aria-label={t('balloons.room.label')}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={ALL_ROOMS}>
                {t('balloons.room.all')}
              </SelectItem>
              {board.rooms.map((r) => (
                <SelectItem key={r} value={r}>
                  {r}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </header>

      {!board.settings.enabled && (
        <p
          role="status"
          className="rounded-lg border bg-muted/40 px-3 py-2 text-sm text-muted-foreground"
        >
          {isManager ? (
            <button
              type="button"
              className="text-left underline-offset-2 hover:underline"
              onClick={() => setTab('setup')}
            >
              {t('balloons.notice.offManager')}
            </button>
          ) : (
            t('balloons.notice.off')
          )}
        </p>
      )}

      <Tabs value={tab} onValueChange={(v) => setTab(v as Tab)}>
        <TabsList className="flex h-11 w-full overflow-x-auto">
          <TabsTrigger value="queue" className="h-9 flex-1 gap-1.5 px-2">
            {t('balloons.tab.queue')}
            <Count count={counts.waiting} />
          </TabsTrigger>
          <TabsTrigger value="mine" className="h-9 flex-1 gap-1.5 px-2">
            {t('balloons.tab.mine')}
            <Count count={counts.mine} tone="primary" />
          </TabsTrigger>
          {counts.fetch > 0 && (
            <TabsTrigger value="fetch" className="h-9 flex-1 gap-1.5 px-2">
              {t('balloons.tab.fetch')}
              <Count count={counts.fetch} tone="danger" />
            </TabsTrigger>
          )}
          <TabsTrigger value="desk" className="h-9 flex-1 px-2">
            {t('balloons.tab.desk')}
          </TabsTrigger>
          {isManager && (
            <TabsTrigger value="setup" className="h-9 flex-1 gap-1.5 px-2">
              {t('balloons.tab.setup')}
              {needsSetup && (
                <span
                  className="h-2 w-2 rounded-full bg-amber-500"
                  aria-label={t('balloons.setup.needsAttention')}
                />
              )}
            </TabsTrigger>
          )}
        </TabsList>

        <TabsContent value="queue" className="mt-3">
          <QueueView
            board={board}
            room={room}
            problems={problems}
            now={now}
            busy={busy}
            take={take}
          />
        </TabsContent>
        <TabsContent value="mine" className="mt-3">
          <MineView
            board={board}
            problems={problems}
            busy={busy}
            deliver={deliver}
            giveBack={(card) => void move('release', itemsOf(card))}
          />
        </TabsContent>
        {counts.fetch > 0 && (
          <TabsContent value="fetch" className="mt-3">
            <FetchView
              board={board}
              problems={problems}
              busy={busy}
              retrieved={(items) => void move('retrieved', items)}
            />
          </TabsContent>
        )}
        <TabsContent value="desk" className="mt-3">
          <DeskPanel
            board={board}
            problems={problems}
            now={now}
            busy={busy}
            move={move}
          />
        </TabsContent>
        {isManager && (
          <TabsContent value="setup" className="mt-3">
            <SetupPanel board={board} />
          </TabsContent>
        )}
      </Tabs>
    </>
  );
}
