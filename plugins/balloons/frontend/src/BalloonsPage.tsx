import { useServerNow } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { LIVE_POLL_FACTOR, useLiveQuery } from '@broccoli/web-sdk/live';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  Button,
  EmptyState,
  PageLayout,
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
import { keepPreviousData, useQueryClient } from '@tanstack/react-query';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useLocation } from 'react-router';

import { DeskPanel } from './components/DeskPanel';
import { FetchView } from './components/FetchView';
import { Count } from './components/List';
import { itemsOf, MineView } from './components/MineView';
import { QueueView } from './components/QueueView';
import { SetupPanel } from './components/SetupPanel';
import { useMoves } from './hooks/useMoves';
import { usePersistentState } from './hooks/usePersistentState';
import {
  balloonKeys,
  balloonsLive,
  BOARD_POLL_MS,
  useBalloonsApi,
} from './lib/api';
import { roomIn, withMine } from './lib/board';
import { contestIdOf } from './lib/contest-route';
import type { Board, Item, TeamCard } from './types';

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
  const query = useLiveQuery<Board>({
    queryKey: balloonKeys.board(contestId, room),
    // The board is shared by every runner of the room and may be a second
    // old; what the caller carries is read fresh beside it, so their own
    // move shows at once.
    queryFn: async () => {
      const [board, mine] = await Promise.all([api.board(room), api.mine()]);
      return withMine(board, mine);
    },
    // While live every solve and move is heard; balloons held for the end
    // join the queue when the contest ends, which no event tells, so a board
    // holding some keeps its pace.
    pace: (board, live) =>
      live && board?.counts.held === 0
        ? BOARD_POLL_MS * LIVE_POLL_FACTOR
        : BOARD_POLL_MS,
    live: { ...balloonsLive(contestId), livePace: null },
    placeholderData: keepPreviousData,
  });
  // Held balloons join the queue when the contest ends, which no event
  // tells: the board's own poll sees it, and the lists, which poll seldom
  // while live, read again with it.
  const queryClient = useQueryClient();
  const held = query.data?.counts.held;
  const lastHeld = useRef(held);
  useEffect(() => {
    const before = lastHeld.current;
    lastHeld.current = held;
    if (held !== undefined && before !== undefined && held < before) {
      void queryClient.invalidateQueries({
        queryKey: balloonKeys.lists(contestId),
      });
    }
  }, [held, contestId, queryClient]);
  // A room remembered from an earlier seat plan that no longer exists: every
  // room shows, and the runner is told until they pick one.
  const rooms = query.data?.rooms;
  const [lostRoom, setLostRoom] = useState<string | null>(null);
  useEffect(() => {
    if (rooms && room !== '' && !roomIn(rooms, room)) {
      setLostRoom(room);
      setRoom(ALL_ROOMS);
    }
  }, [rooms, room, setRoom]);

  return (
    <PageLayout
      pageId="balloons"
      title={t('balloons.page.title')}
      contentClassName="flex flex-col gap-3"
    >
      <QueryView query={query} failure={t('balloons.page.loadFailed')}>
        {(board) => (
          <BoardView
            board={board}
            room={roomIn(board.rooms, room) ?? ''}
            lostRoom={lostRoom}
            setRoom={(r) => {
              setLostRoom(null);
              setRoom(r === '' ? ALL_ROOMS : r);
            }}
          />
        )}
      </QueryView>
    </PageLayout>
  );
}

/** Where `card` goes, as a toast names it: the seat, or the team without. */
const placeOf = (card: TeamCard) =>
  card.team?.seat ?? card.team?.display_name ?? '';

function BoardView({
  board,
  room,
  lostRoom,
  setRoom,
}: {
  board: Board;
  room: string;
  /** The room the runner had chosen, once the contest no longer has it. */
  lostRoom: string | null;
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
        toast.success(t('balloons.toast.delivered', { seat: placeOf(card) }), {
          action: {
            label: t('balloons.action.undo'),
            onClick: () => void move('undeliver', mine),
          },
        });
      },
    });
  };

  const giveBack = (card: TeamCard) => {
    void move('release', itemsOf(card), {
      onDone: (outcomes) => {
        const back = outcomes
          .filter((o) => o.state === null)
          .map(({ user_id, problem_id }) => ({ user_id, problem_id }));
        if (back.length === 0) return;
        toast.success(
          t('balloons.toast.gaveBack', {
            count: back.length,
            seat: placeOf(card),
          }),
          {
            action: {
              label: t('balloons.action.undo'),
              onClick: () => void move('claim', back),
            },
          },
        );
      },
    });
  };

  return (
    <>
      {(board.rooms.length > 1 || room !== '') && (
        <div className="flex justify-end">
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
        </div>
      )}

      {lostRoom !== null && (
        <p
          role="status"
          className="flex items-center justify-between gap-2 rounded-lg border border-amber-300 bg-amber-50 px-3 py-1 text-sm text-amber-900 dark:border-amber-900 dark:bg-amber-950/40 dark:text-amber-200"
        >
          {t('balloons.room.gone', { room: lostRoom })}
          <Button variant="ghost" size="sm" onClick={() => setRoom('')}>
            {t('balloons.room.ok')}
          </Button>
        </p>
      )}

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
        {/* A strip too narrow for every tab takes a second line: a tab that
            scrolled out of sight would not be found. */}
        <TabsList className="flex h-auto min-h-11 w-full flex-wrap">
          <TabsTrigger value="queue" className="h-9 flex-auto gap-1.5 px-2">
            {t('balloons.tab.queue')}
            <Count count={counts.waiting} />
          </TabsTrigger>
          <TabsTrigger value="mine" className="h-9 flex-auto gap-1.5 px-2">
            {t('balloons.tab.mine')}
            <Count count={counts.mine} tone="primary" />
          </TabsTrigger>
          {counts.fetch > 0 && (
            <TabsTrigger value="fetch" className="h-9 flex-auto gap-1.5 px-2">
              {t('balloons.tab.fetch')}
              <Count count={counts.fetch} tone="danger" />
            </TabsTrigger>
          )}
          <TabsTrigger value="desk" className="h-9 flex-auto px-2">
            {t('balloons.tab.desk')}
          </TabsTrigger>
          {isManager && (
            <TabsTrigger value="setup" className="h-9 flex-auto gap-1.5 px-2">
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

        <TabsContent value="queue">
          <QueueView
            board={board}
            room={room}
            problems={problems}
            now={now}
            busy={busy}
            take={take}
          />
        </TabsContent>
        <TabsContent value="mine">
          <MineView
            board={board}
            problems={problems}
            busy={busy}
            openFetch={() => setTab('fetch')}
            deliver={deliver}
            giveBack={giveBack}
          />
        </TabsContent>
        {counts.fetch > 0 && (
          <TabsContent value="fetch">
            <FetchView
              board={board}
              problems={problems}
              busy={busy}
              retrieved={(items) => void move('retrieved', items)}
            />
          </TabsContent>
        )}
        <TabsContent value="desk">
          <DeskPanel
            board={board}
            problems={problems}
            now={now}
            busy={busy}
            move={move}
          />
        </TabsContent>
        {isManager && (
          <TabsContent value="setup">
            <SetupPanel board={board} />
          </TabsContent>
        )}
      </Tabs>
    </>
  );
}
