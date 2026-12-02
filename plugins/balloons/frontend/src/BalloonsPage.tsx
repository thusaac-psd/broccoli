import { useServerNow } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  Button,
  EmptyState,
  Input,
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
import { useQuery } from '@tanstack/react-query';
import {
  AlertTriangle,
  Balloon as BalloonIcon,
  Lock,
  MapPin,
  PackageOpen,
  Palette,
  Search,
} from 'lucide-react';
import { type ReactNode, useMemo, useState } from 'react';
import { Link, useLocation } from 'react-router';

import { BalloonDot } from './components/BalloonChip';
import { DeskPanel } from './components/DeskPanel';
import { SetupPanel } from './components/SetupPanel';
import { ShowMoreButton, useShowMore } from './components/ShowMore';
import {
  DeliverButton,
  GiveBackButton,
  TakeButton,
  TeamCard,
} from './components/TeamCard';
import { useMoves } from './hooks/useMoves';
import { usePersistentState } from './hooks/usePersistentState';
import { balloonKeys, useBalloonsApi } from './lib/api';
import {
  byRoom,
  itemOf,
  matchesCard,
  pickupList,
  roomsOf,
  type TeamCard as Card,
  teamCards,
} from './lib/board';
import { contestIdOf } from './lib/contest-route';
import type { Board, Problem } from './types';

/** How often the board asks for news: balloons wait seconds, not minutes. */
const BOARD_POLL_MS = 4_000;

const ALL_ROOMS = '__all__';

/** Cards a list shows before "Show more": about two phone screens. */
const CARD_STEP = 12;
/** Rows of balloons to fetch back shown before "Show more". */
const REVOKED_STEP = 5;
/** Teams in the queue and in hand above which runners get a search box. */
const SEARCH_FROM = 12;

type Tab = 'queue' | 'mine' | 'desk' | 'setup';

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
  const query = useQuery({
    queryKey: balloonKeys.board(contestId),
    queryFn: () => api.board(),
    refetchInterval: pollInterval(BOARD_POLL_MS),
  });

  return (
    <div className="mx-auto flex w-full max-w-5xl flex-col gap-4 px-4 py-4 md:px-6 md:py-6">
      <QueryView query={query} failure={t('balloons.page.loadFailed')}>
        {(board) => <BoardView board={board} />}
      </QueryView>
    </div>
  );
}

function BoardView({ board }: { board: Board }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { user } = useAuth();
  const isManager = user?.permissions?.includes(CONTEST_MANAGE) ?? false;
  const contestId = board.contest.id;
  const me = useMemo(
    () => ({ id: board.me, name: user?.username ?? '' }),
    [board.me, user?.username],
  );
  const { move, busy } = useMoves(contestId, me);
  // Ages tick with the server's clock, not the page's.
  const now = useServerNow(15_000) / 1000;

  const [tab, setTab] = usePersistentState<Tab>(
    `balloons.tab.${contestId}`,
    'queue',
    (v): v is Tab =>
      v === 'queue' ||
      v === 'mine' ||
      v === 'desk' ||
      (v === 'setup' && isManager),
  );
  const rooms = useMemo(() => roomsOf(board), [board]);
  const [roomChoice, setRoom] = usePersistentState<string>(
    `balloons.room.${contestId}`,
    ALL_ROOMS,
    (v): v is string => typeof v === 'string',
  );
  const room =
    roomChoice === ALL_ROOMS || rooms.includes(roomChoice)
      ? roomChoice
      : ALL_ROOMS;
  const inRoom = (card: Card) =>
    room === ALL_ROOMS || (card.team?.room ?? null) === room;

  const problems = useMemo(
    () => new Map(board.problems.map((p) => [p.problem_id, p])),
    [board.problems],
  );
  const has = (userId: number) => board.delivered_by_team[String(userId)] ?? [];

  const [query, setQuery] = useState('');
  const found = (card: Card) => matchesCard(card, query);

  const roomQueue = teamCards(
    board,
    (b) => b.state === 'waiting',
    'oldest',
  ).filter(inRoom);
  const queue = roomQueue.filter(found);
  const held = teamCards(board, (b) => b.state === 'held', 'seat')
    .filter(inRoom)
    .filter(found);
  const allMine = teamCards(
    board,
    (b) => b.state === 'claimed' && b.runner_id === board.me,
    'seat',
  );
  const mine = allMine.filter(found);
  const revoked = board.active.filter((b) => b.state === 'revoked');
  const waitingCount = roomQueue.reduce((n, c) => n + c.balloons.length, 0);
  const mineBalloons = allMine.flatMap((c) => c.balloons);
  // A search box only once there are more teams than a screen holds.
  const searchable =
    query !== '' || roomQueue.length + allMine.length > SEARCH_FROM;
  const heldCount = board.active.filter((b) => b.state === 'held').length;
  const uncolored = board.problems.filter((p) => !p.color);

  const take = (cards: Card[]) =>
    void move(
      'claim',
      cards.flatMap((c) => c.balloons.map(itemOf)),
    );

  const deliver = (card: Card) => {
    const items = card.balloons.map(itemOf);
    void move('deliver', items, {
      onDone: (outcomes) => {
        if (!outcomes.some((o) => o.state === 'delivered')) return;
        toast.success(
          t('balloons.toast.delivered', {
            seat: card.team?.seat ?? card.team?.display_name ?? '',
          }),
          {
            action: {
              label: t('balloons.action.undo'),
              onClick: () => void move('undeliver', items),
            },
          },
        );
      },
    });
  };

  const holdFrom =
    board.contest.end_time - board.settings.hold_last_minutes * 60;

  return (
    <>
      <header className="flex flex-wrap items-end justify-between gap-3">
        <div className="min-w-0">
          <h1 className="flex items-center gap-2 text-2xl font-semibold tracking-tight">
            <BalloonIcon className="h-6 w-6 text-primary" aria-hidden />
            {t('balloons.page.title')}
          </h1>
          <p className="truncate text-sm text-muted-foreground">
            {t('balloons.page.subtitle', {
              contest: board.contest.title,
              delivered: String(board.delivered_count),
            })}
          </p>
        </div>
        {rooms.length > 1 && (
          <div className="flex items-center gap-2">
            <MapPin className="h-4 w-4 text-muted-foreground" aria-hidden />
            <Select value={room} onValueChange={setRoom}>
              <SelectTrigger
                className="h-10 w-44"
                aria-label={t('balloons.room.label')}
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={ALL_ROOMS}>
                  {t('balloons.room.all')}
                </SelectItem>
                {rooms.map((r) => (
                  <SelectItem key={r} value={r}>
                    {r}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        )}
      </header>

      {!board.settings.enabled && (
        <Notice tone="muted" icon={<BalloonIcon className="h-4 w-4" />}>
          {isManager ? (
            <>
              {t('balloons.notice.offManager')}{' '}
              <button
                type="button"
                className="font-medium underline underline-offset-2"
                onClick={() => setTab('setup')}
              >
                {t('balloons.notice.openSetup')}
              </button>
            </>
          ) : (
            t('balloons.notice.off')
          )}
        </Notice>
      )}

      {revoked.length > 0 && (
        <section
          aria-labelledby="balloons-revoked"
          className="rounded-xl border border-red-300 bg-red-50 p-4 dark:border-red-900 dark:bg-red-950/30"
        >
          <h2
            id="balloons-revoked"
            className="flex items-center gap-2 text-sm font-semibold text-red-800 dark:text-red-300"
          >
            <AlertTriangle className="h-4 w-4" aria-hidden />
            {t('balloons.revoked.title', { count: revoked.length })}
          </h2>
          <p className="mt-1 text-xs text-red-800/80 dark:text-red-300/80">
            {t('balloons.revoked.description')}
          </p>
          <RevokedList
            revoked={revoked}
            render={(b) => {
              const team = board.teams[String(b.user_id)];
              const problem = problems.get(b.problem_id);
              return (
                <li
                  key={`${b.user_id}-${b.problem_id}`}
                  className="flex flex-wrap items-center gap-3 rounded-lg bg-background p-2.5"
                >
                  {problem && <BalloonDot problem={problem} />}
                  <div className="min-w-0 flex-1 text-sm">
                    <p className="font-semibold">
                      {team?.seat ?? t('balloons.card.noSeat')}
                      <span className="ml-2 font-normal">
                        {team?.display_name}
                      </span>
                    </p>
                    <p className="text-xs text-muted-foreground">
                      {b.runner_name
                        ? t('balloons.revoked.runner', {
                            runner: b.runner_name,
                          })
                        : null}
                    </p>
                  </div>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    onClick={() => void move('retrieved', [itemOf(b)])}
                  >
                    {t('balloons.action.retrieved')}
                  </Button>
                </li>
              );
            }}
          />
        </section>
      )}

      <Tabs value={tab} onValueChange={(v) => setTab(v as Tab)}>
        <TabsList className="flex h-11 w-full">
          <TabsTrigger value="queue" className="h-9 flex-1 gap-1.5">
            {t('balloons.tab.queue')}
            <CountBadge count={waitingCount} />
          </TabsTrigger>
          <TabsTrigger value="mine" className="h-9 flex-1 gap-1.5">
            {t('balloons.tab.mine')}
            <CountBadge count={mineBalloons.length} tone="primary" />
          </TabsTrigger>
          <TabsTrigger value="desk" className="h-9 flex-1">
            {t('balloons.tab.desk')}
          </TabsTrigger>
          {isManager && (
            <TabsTrigger value="setup" className="h-9 flex-1 gap-1.5">
              {t('balloons.tab.setup')}
              {(uncolored.length > 0 || !board.settings.enabled) && (
                <span
                  className="h-2 w-2 rounded-full bg-amber-500"
                  aria-label={t('balloons.setup.needsAttention')}
                />
              )}
            </TabsTrigger>
          )}
        </TabsList>

        <TabsContent value="queue" className="mt-4 flex flex-col gap-4">
          {isManager && uncolored.length > 0 && board.settings.enabled && (
            <Notice tone="warn" icon={<Palette className="h-4 w-4" />}>
              {t('balloons.notice.uncolored', {
                problems: format.list(uncolored.map((p) => p.label)),
              })}{' '}
              <button
                type="button"
                className="font-medium underline underline-offset-2"
                onClick={() => setTab('setup')}
              >
                {t('balloons.notice.setColors')}
              </button>
            </Notice>
          )}
          {searchable && <SearchBox value={query} onChange={setQuery} />}
          {queue.length === 0 ? (
            <EmptyState icon={<PackageOpen className="h-8 w-8" />}>
              {query
                ? t('balloons.search.noMatch', { query })
                : t(
                    room === ALL_ROOMS
                      ? 'balloons.queue.empty'
                      : 'balloons.queue.emptyRoom',
                    { room },
                  )}
            </EmptyState>
          ) : (
            byRoom(queue).map((group) => (
              <RoomGroup
                key={group.room ?? ''}
                room={group.room}
                cards={group.cards}
                showHeading={rooms.length > 1 || group.room === null}
                busy={busy}
                onTakeAll={() => take(group.cards)}
                render={(card) => (
                  <TeamCard
                    key={card.userId}
                    card={card}
                    problems={problems}
                    has={has(card.userId)}
                    now={now}
                    actions={<TakeButton onClick={() => take([card])} />}
                  />
                )}
              />
            ))
          )}

          {held.length > 0 && (
            <details className="rounded-xl border bg-muted/30 p-4">
              <summary className="flex cursor-pointer items-center gap-2 text-sm font-medium">
                <Lock className="h-4 w-4" aria-hidden />
                {t('balloons.held.title', {
                  count: heldCount,
                  time: format.time(holdFrom * 1000),
                })}
              </summary>
              <p className="mt-2 text-xs text-muted-foreground">
                {t('balloons.held.description')}
              </p>
              <CardList
                className="mt-3"
                cards={held}
                render={(card) => (
                  <TeamCard
                    key={card.userId}
                    card={card}
                    problems={problems}
                    has={has(card.userId)}
                    now={now}
                    held
                  />
                )}
              />
            </details>
          )}
        </TabsContent>

        <TabsContent value="mine" className="mt-4 flex flex-col gap-4">
          {allMine.length === 0 ? (
            <EmptyState icon={<BalloonIcon className="h-8 w-8" />}>
              {t('balloons.mine.empty')}
            </EmptyState>
          ) : (
            <>
              <PickupList items={pickupList(mineBalloons, board.problems)} />
              {searchable && <SearchBox value={query} onChange={setQuery} />}
              {mine.length === 0 && (
                <EmptyState icon={<BalloonIcon className="h-8 w-8" />}>
                  {t('balloons.search.noMatch', { query })}
                </EmptyState>
              )}
              <CardList
                cards={mine}
                render={(card) => (
                  <TeamCard
                    key={card.userId}
                    card={card}
                    problems={problems}
                    has={has(card.userId)}
                    now={now}
                    actions={
                      <>
                        <DeliverButton onClick={() => deliver(card)} />
                        <GiveBackButton
                          onClick={() =>
                            void move('release', card.balloons.map(itemOf))
                          }
                        />
                      </>
                    }
                  />
                )}
              />
            </>
          )}
        </TabsContent>

        <TabsContent value="desk" className="mt-4">
          <DeskPanel
            board={board}
            problems={problems}
            now={now}
            busy={busy}
            move={move}
          />
        </TabsContent>

        {isManager && (
          <TabsContent value="setup" className="mt-4">
            <SetupPanel board={board} />
          </TabsContent>
        )}
      </Tabs>

      {board.unseated_count > 0 && tab !== 'setup' && (
        <p className="text-xs text-muted-foreground">
          {t('balloons.notice.unseated', {
            count: board.unseated_count,
            total: String(board.participant_count),
          })}{' '}
          {isManager && (
            <Link
              className="font-medium underline underline-offset-2"
              to={`/contests/${contestId}?manage=seats`}
            >
              {t('balloons.notice.setSeats')}
            </Link>
          )}
        </p>
      )}
    </>
  );
}

function CountBadge({
  count,
  tone = 'muted',
}: {
  count: number;
  tone?: 'muted' | 'primary';
}) {
  if (count === 0) return null;
  return (
    <span
      className={
        tone === 'primary'
          ? 'rounded-full bg-primary px-1.5 text-xs font-semibold tabular-nums text-primary-foreground'
          : 'rounded-full bg-foreground/10 px-1.5 text-xs font-semibold tabular-nums'
      }
    >
      {count}
    </span>
  );
}

function Notice({
  tone,
  icon,
  children,
}: {
  tone: 'warn' | 'muted';
  icon: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <div
      role="status"
      className={
        tone === 'warn'
          ? 'flex items-start gap-2 rounded-lg border border-amber-300 bg-amber-50 px-3 py-2.5 text-sm text-amber-900 dark:border-amber-800 dark:bg-amber-950/30 dark:text-amber-200'
          : 'flex items-start gap-2 rounded-lg border bg-muted/40 px-3 py-2.5 text-sm text-muted-foreground'
      }
    >
      <span className="mt-0.5 shrink-0" aria-hidden>
        {icon}
      </span>
      <p>{children}</p>
    </div>
  );
}

/** What to fetch from the balloon desk before walking out. */
function PickupList({
  items,
}: {
  items: { problem: Problem; count: number }[];
}) {
  const { t } = useTranslation();
  return (
    <section
      aria-labelledby="balloons-pickup"
      className="rounded-xl border bg-card p-4"
    >
      <h2 id="balloons-pickup" className="text-sm font-semibold">
        {t('balloons.mine.pickup')}
      </h2>
      <ul className="mt-3 flex flex-wrap gap-3">
        {items.map(({ problem, count }) => (
          <li key={problem.problem_id} className="flex items-center gap-2">
            <BalloonDot problem={problem} size="lg" />
            <span className="text-lg font-semibold tabular-nums">
              {t('balloons.mine.times', { count: count })}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** Finds a team by seat, name or username across the runner's lists. */
function SearchBox({
  value,
  onChange,
}: {
  value: string;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="relative">
      <Search
        className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground"
        aria-hidden
      />
      <Input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        aria-label={t('balloons.search.label')}
        placeholder={t('balloons.search.placeholder')}
        className="h-11 text-base"
        // The host's input padding outranks a plugin's utility class, so the
        // room for the icon is set inline.
        style={{ paddingLeft: '2.25rem' }}
      />
    </div>
  );
}

/** Team cards in a grid, a screenful at a time. */
function CardList({
  cards,
  render,
  className,
}: {
  cards: Card[];
  render: (card: Card) => ReactNode;
  className?: string;
}) {
  const { visible, hidden, more } = useShowMore(cards, CARD_STEP);
  return (
    <div className={className}>
      <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
        {visible.map(render)}
      </div>
      {hidden > 0 && (
        <div className="mt-3">
          <ShowMoreButton hidden={hidden} step={CARD_STEP} onClick={more} />
        </div>
      )}
    </div>
  );
}

/** One room's waiting cards, with a way to take the whole room at once. */
function RoomGroup({
  room,
  cards,
  showHeading,
  busy,
  onTakeAll,
  render,
}: {
  room: string | null;
  cards: Card[];
  showHeading: boolean;
  busy: boolean;
  onTakeAll: () => void;
  render: (card: Card) => ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <section className="flex flex-col gap-3">
      {showHeading && (
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-sm font-semibold text-muted-foreground">
            {room ?? t('balloons.room.none')}
            <span className="ml-2 font-normal">
              {t('balloons.room.teams', { count: cards.length })}
            </span>
          </h2>
          {cards.length > 1 && (
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={onTakeAll}
            >
              {t('balloons.action.takeAll', { count: cards.length })}
            </Button>
          )}
        </div>
      )}
      <CardList cards={cards} render={render} />
    </section>
  );
}

/** Balloons to fetch back, a few at a time. */
function RevokedList({
  revoked,
  render,
}: {
  revoked: Board['active'];
  render: (balloon: Board['active'][number]) => ReactNode;
}) {
  const { visible, hidden, more } = useShowMore(revoked, REVOKED_STEP);
  return (
    <>
      <ul className="mt-3 flex flex-col gap-2">{visible.map(render)}</ul>
      {hidden > 0 && (
        <div className="mt-2">
          <ShowMoreButton hidden={hidden} step={REVOKED_STEP} onClick={more} />
        </div>
      )}
    </>
  );
}
