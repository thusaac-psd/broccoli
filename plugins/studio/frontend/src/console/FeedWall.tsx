import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import {
  Button,
  Input,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import {
  memo,
  type ReactNode,
  type RefObject,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';

import { scoreText } from '../cells.ts';
import { seatLabel } from '../feed/team-search.ts';
import type { BoardFeed, BoardRow, Capture, RelayTeam } from '../feed/types.ts';
import type { FeedToken, Pictures } from '../feed/use-screen-feed.ts';
import {
  liveTiles,
  nextCap,
  playOrder,
  schools,
  type TileWhy,
  tileWhy,
  WALL_FILTERS,
  WALL_LIVE_MAX,
  WALL_TOP,
  WALL_VIEWS,
  type WallFilter,
  wallTeams,
  type WallView,
  warmth,
} from '../feed/wall.ts';
import { type FeedState, feedUrl, playWhep } from '../feed/whep.ts';
import { useRelayStatus } from '../setup/TeamFeeds.tsx';
import { placeOf } from '../standing.ts';
import { useStudioApi } from './api.ts';
import { dwell, useLooking } from './looking.ts';

/** How often the wall reads whether machines send their small copies. */
const CAPTURE_POLL_MS = 10_000;
/** How long the wall watches its own frames before it plays more or fewer. */
const LAG_WINDOW_MS = 2_000;
/** How long the wall waits for a scroll to settle before it plays the
    tiles now on screen. */
const SCROLL_SETTLE_MS = 300;
/** The value of the school picker that picks every school. */
const ANY_SCHOOL = '*';

const hiddenNow = () => document.hidden;
const onVisibility = (done: () => void) => {
  document.addEventListener('visibilitychange', done);
  return () => document.removeEventListener('visibilitychange', done);
};

/**
 * Every team as a tile playing the small copies of its screen and webcam,
 * so the director sees who to cut to before cutting. A tile picks the team
 * as its standings row does: its card to preview, or in or out of a split.
 * Only tiles on screen play, at most a cap that shrinks while the console
 * stutters; the rest rest on their last frame, and a hidden tab plays none.
 */
export const FeedWall = memo(function FeedWall({
  contestId,
  board,
  relayUrl,
  feedToken,
  pictures,
  inPreview,
  onAir,
  suggested,
  reasons,
  heldBack,
  screens,
  screensWhileHeld,
  onTeam,
  onTake,
  look,
  query,
  onQuery,
  beside = false,
  filterRef,
  heading,
}: {
  contestId: number;
  board: BoardFeed | null;
  relayUrl: string | null;
  feedToken: FeedToken;
  pictures: Pictures;
  inPreview: number | null;
  onAir: number | null;
  suggested: readonly number[];
  /** Why each suggested team is worth a cut, in a line. */
  reasons: ReadonlyMap<number, string>;
  /** The board holds results back. */
  heldBack: boolean;
  /** Team screens may go on air (`screensOnAir`). */
  screens: boolean;
  /** Staff let screens on air while results are hidden. */
  screensWhileHeld: boolean;
  onTeam: (row: BoardRow) => void;
  onTake: () => void;
  /** Which teams the wall shows and what each tile plays, kept by the
      console so they outlast the wall. */
  look: WallLook;
  /** The search the wall shares with the standings. */
  query: string;
  onQuery: (query: string) => void;
  /** The standings beside the wall hold the search box, and a team picked
      there is scrolled to here. */
  beside?: boolean;
  filterRef?: RefObject<HTMLInputElement | null>;
  /** Shown in place of the title: the switch back to the standings. */
  heading?: ReactNode;
}) {
  const { t } = useTranslation();
  const id = useId();
  const studio = useStudioApi(contestId);
  const { filter, setFilter, view, setView, school, setSchool } = look;
  const setQuery = onQuery;

  const relayState = useQueryState(useRelayStatus(contestId));
  const relay = relayState.status === 'data' ? relayState.data : null;
  const relayTeams = useMemo(() => {
    const teams = new Map<number, RelayTeam>();
    for (const team of relay?.teams ?? []) teams.set(team.user_id, team);
    return teams;
  }, [relay]);
  const captureState = useQueryState(
    useLiveQuery<Capture>({
      queryKey: ['studio', String(contestId), 'capture'],
      queryFn: studio.capture,
      pace: CAPTURE_POLL_MS,
      live: {
        pollOnly:
          'machines report by beating, with no event: their state moves with time',
      },
    }),
  );
  // Until the setting is read, tiles try to play.
  const thumbs =
    captureState.status === 'data' ? captureState.data.thumbs : true;
  const onDemand =
    captureState.status === 'data' && captureState.data.on_demand;

  // With on-demand feeds, the team the pointer rests on and the one picked
  // warm, so a cut to either plays its full feed at once.
  const [hovered, setHovered] = useState<number | null>(null);
  const hover = useMemo(() => dwell(setHovered), []);
  useEffect(() => () => hover.stop(), [hover]);
  useLooking(studio.looking, hovered, inPreview, onDemand);

  const rows = useMemo(() => board?.rows ?? [], [board]);
  const shown = useMemo(
    () =>
      wallTeams(rows, {
        filter,
        around: inPreview ?? onAir,
        suggested,
        school,
        query,
        seats: relayTeams,
      }),
    [filter, inPreview, onAir, query, relayTeams, rows, school, suggested],
  );
  // The tiles on the wall, which the effects below follow: a poll that
  // leaves them as they were changes none of them.
  const tileKey = shown.map((row) => row.user_id).join(',');
  const schoolNames = useMemo(() => schools(rows), [rows]);

  // Which tiles are on screen, by team.
  const listRef = useRef<HTMLUListElement>(null);
  const [visible, setVisible] = useState<ReadonlySet<number>>(new Set());
  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const seen = new Set<number>();
    // The first answer applies at once; later ones wait for the scroll to
    // settle, so a fast scroll past dozens of tiles opens no feeds.
    let first = true;
    let settle: ReturnType<typeof setTimeout> | undefined;
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const team = Number((entry.target as HTMLElement).dataset.team);
          if (entry.isIntersecting) seen.add(team);
          else seen.delete(team);
        }
        clearTimeout(settle);
        if (first) {
          first = false;
          setVisible(new Set(seen));
          return;
        }
        settle = setTimeout(() => setVisible(new Set(seen)), SCROLL_SETTLE_MS);
      },
      { root: list, rootMargin: '0px' },
    );
    for (const tile of list.querySelectorAll('[data-team]')) {
      observer.observe(tile);
    }
    return () => {
      clearTimeout(settle);
      observer.disconnect();
    };
  }, [tileKey]);

  // Beside the standings, the team picked there comes into view here, once
  // for each pick: a board that refreshes, or reorders its teams, never
  // moves a wall the director scrolled. A pick whose tile a filter hides is shown when it appears.
  const toShow = useRef<number | null>(null);
  useEffect(() => {
    toShow.current = beside ? inPreview : null;
  }, [beside, inPreview]);
  useEffect(() => {
    const team = toShow.current;
    if (team === null) return;
    const list = listRef.current;
    const tile = list?.querySelector<HTMLElement>(`[data-team="${team}"]`);
    if (!list || !tile) return;
    toShow.current = null;
    scrollWithin(list, tile);
  }, [beside, inPreview, tileKey]);

  // Fewer tiles play while the console's own frames run long. The first
  // window after the wall opens lays out every tile, and a hidden tab draws
  // no frames at all: neither says the console stutters, so neither counts.
  const [cap, setCap] = useState(WALL_LIVE_MAX);
  useEffect(() => {
    let frame = 0;
    let last = performance.now();
    let longest = 0;
    let windowStart = last;
    let counts = false;
    const restart = () => {
      last = performance.now();
      longest = 0;
      windowStart = last;
      counts = false;
    };
    const tick = (at: number) => {
      longest = Math.max(longest, at - last);
      last = at;
      if (at - windowStart >= LAG_WINDOW_MS) {
        const worst = longest;
        if (counts) setCap((current) => nextCap(current, worst));
        longest = 0;
        windowStart = at;
        counts = true;
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    document.addEventListener('visibilitychange', restart);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener('visibilitychange', restart);
    };
  }, []);

  const hidden = useSyncExternalStore(onVisibility, hiddenNow);
  const order = useMemo(
    () => playOrder(shown, { thumbs, teams: relayTeams, view }),
    [relayTeams, shown, thumbs, view],
  );
  const live = useMemo(
    () => liveTiles(order, visible, cap, hidden),
    [cap, hidden, order, visible],
  );

  // The token is read when a tile asks the relay, so a new one never
  // restarts a tile that plays.
  const tokenRef = useRef(feedToken);
  tokenRef.current = feedToken;
  const token = useCallback<FeedToken>(() => tokenRef.current(), []);

  return (
    <section
      className="flex min-h-0 flex-col overflow-hidden rounded-md border"
      aria-labelledby={id}
      data-testid="feed-wall"
    >
      {/* The first row is laid out as the standings' is: the switch, then
          the search, so neither moves between the two. */}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b px-3 py-1.5 text-xs text-muted-foreground">
        <h2
          id={id}
          className={
            heading ? 'sr-only' : 'text-sm font-semibold text-foreground'
          }
        >
          {t('studio.console.wall.title')}
        </h2>
        {heading}
        <span data-testid="wall-live">
          {t('studio.console.wall.live', {
            live: live.size,
            total: shown.length,
          })}
        </span>
        {cap < WALL_LIVE_MAX ? (
          <span className="text-amber-700 dark:text-amber-400">
            {t('studio.console.wall.easing', { tiles: cap })}
          </span>
        ) : null}
        {screensWhileHeld ? (
          <span
            className="font-semibold text-amber-700 dark:text-amber-400"
            data-testid="wall-held"
          >
            {t('studio.console.status.screensWhileHeld')}
          </span>
        ) : !screens && view !== 'cam' ? (
          <span
            className="text-amber-700 dark:text-amber-400"
            data-testid="wall-held"
          >
            {heldBack
              ? t('studio.console.wall.held')
              : t('studio.console.wall.unread')}
          </span>
        ) : null}
        <div
          className={cn(
            'relative ml-auto w-56 max-w-full text-sm',
            beside && 'hidden',
          )}
        >
          <Input
            ref={beside ? undefined : filterRef}
            value={query}
            aria-label={t('studio.console.wall.find')}
            placeholder={t('studio.console.wall.findHint')}
            className="h-7 pr-7 text-sm"
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              // Enter and Esc end an input method's composing, not the search.
              if (event.nativeEvent.isComposing) return;
              if (event.key === 'Enter' && shown[0]) {
                onTeam(shown[0]);
                setQuery('');
                event.currentTarget.blur();
              }
              if (event.key === 'Escape') {
                setQuery('');
                event.currentTarget.blur();
              }
            }}
          />
          <kbd className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 rounded border px-1 font-mono text-xs text-muted-foreground">
            /
          </kbd>
        </div>
      </div>
      <div
        className="flex flex-wrap items-center gap-x-3 gap-y-1.5 border-b px-3 py-1.5"
        data-testid="wall-toolbar"
      >
        <Choice
          label={t('studio.console.wall.filter')}
          value={filter}
          options={WALL_FILTERS.map((value) => ({
            value,
            label: t(`studio.console.wall.filters.${value}`, {
              count: WALL_TOP,
            }),
          }))}
          onChange={setFilter}
          testId="wall-filter"
        />
        <Choice
          label={t('studio.console.wall.view')}
          value={view}
          options={WALL_VIEWS.map((value) => ({
            value,
            label: t(`studio.console.wall.views.${value}`),
          }))}
          onChange={setView}
          testId="wall-view"
        />
        {schoolNames.length > 1 ? (
          <Select
            value={school ?? ANY_SCHOOL}
            onValueChange={(value) =>
              setSchool(value === ANY_SCHOOL ? null : value)
            }
          >
            <SelectTrigger
              className="h-7 w-auto max-w-40 text-sm"
              aria-label={t('studio.console.wall.school')}
              data-testid="wall-school"
            >
              <SelectValue />
            </SelectTrigger>
            {/* The focus leaves the picker with the pick: kept on it, the
                next key would type ahead in the list, not direct. */}
            <SelectContent onCloseAutoFocus={(event) => event.preventDefault()}>
              <SelectItem value={ANY_SCHOOL}>
                {t('studio.console.wall.anySchool')}
              </SelectItem>
              {schoolNames.map((name) => (
                <SelectItem key={name} value={name}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ) : null}
      </div>
      {!relayUrl ? (
        <p className="p-3 text-sm text-muted-foreground">
          {t('studio.console.wall.noRelay')}
        </p>
      ) : shown.length === 0 ? (
        <p className="p-3 text-sm text-muted-foreground">
          {t(
            filter === 'around' && inPreview === null && onAir === null
              ? 'studio.console.wall.noneAround'
              : 'studio.console.wall.none',
          )}
        </p>
      ) : null}
      <ul
        ref={listRef}
        className="grid min-h-0 flex-1 auto-rows-min grid-cols-[repeat(auto-fill,minmax(13rem,1fr))] gap-2 overflow-y-auto p-2"
        aria-label={t('studio.console.wall.title')}
      >
        {relayUrl
          ? shown.map((row) => (
              <Tile
                key={row.user_id}
                row={row}
                relay={relayUrl}
                contestId={contestId}
                view={view}
                live={live.has(row.user_id)}
                why={tileWhy({
                  relay: true,
                  thumbs,
                  team: relayTeams.get(row.user_id),
                  view,
                  live: live.has(row.user_id),
                })}
                seat={seatLabel(relayTeams.get(row.user_id))}
                warmth={warmth(relayTeams.get(row.user_id), view, onDemand)}
                onHover={hover}
                reason={reasons.get(row.user_id)}
                token={token}
                pictures={pictures}
                inPreview={row.user_id === inPreview}
                onAir={row.user_id === onAir}
                onTeam={onTeam}
                onTake={onTake}
              />
            ))
          : null}
      </ul>
    </section>
  );
});

/** Which teams the wall shows and what each tile plays. */
export interface WallLook {
  filter: WallFilter;
  setFilter: (filter: WallFilter) => void;
  view: WallView;
  setView: (view: WallView) => void;
  school: string | null;
  setSchool: (school: string | null) => void;
}

/** The wall's look, held where it outlasts the wall. */
export function useWallLook(): WallLook {
  const [filter, setFilter] = useState<WallFilter>('all');
  const [view, setView] = useState<WallView>('both');
  const [school, setSchool] = useState<string | null>(null);
  return useMemo(
    () => ({ filter, setFilter, view, setView, school, setSchool }),
    [filter, school, view],
  );
}

/**
 * Scrolls `list`, and nothing outside it, until `item` is in view: to the
 * middle when it was out of view, not at all when it was in.
 */
export function scrollWithin(list: HTMLElement, item: HTMLElement) {
  const frame = list.getBoundingClientRect();
  const box = item.getBoundingClientRect();
  if (box.top >= frame.top && box.bottom <= frame.bottom) return;
  list.scrollTop += box.top - frame.top - (frame.height - box.height) / 2;
}

/** A row of radio buttons, each sized to its label. */
export function Choice<T extends string>({
  label,
  value,
  options,
  onChange,
  testId,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
  testId: string;
}) {
  return (
    <div
      className="flex rounded-md border p-0.5"
      role="radiogroup"
      aria-label={label}
      data-testid={testId}
    >
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={option.value === value}
          className={cn(
            'whitespace-nowrap rounded px-2 py-0.5 text-sm',
            option.value === value
              ? 'bg-accent font-semibold'
              : 'text-muted-foreground hover:text-foreground',
          )}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

const Tile = memo(function Tile({
  row,
  relay,
  contestId,
  view,
  live,
  why,
  seat,
  warmth,
  onHover,
  reason,
  token,
  pictures,
  inPreview,
  onAir,
  onTeam,
  onTake,
}: {
  row: BoardRow;
  relay: string;
  contestId: number;
  view: WallView;
  live: boolean;
  why: TileWhy;
  seat: string | null;
  /** With on-demand feeds: whether a cut plays the full feed at once. */
  warmth: 'warm' | 'cold' | null;
  onHover: { enter: (team: number) => void; leave: () => void };
  reason: string | undefined;
  token: FeedToken;
  pictures: Pictures;
  inPreview: boolean;
  onAir: boolean;
  onTeam: (row: BoardRow) => void;
  onTake: () => void;
}) {
  const { t } = useTranslation();
  const plays = why === null || why === 'resting';
  const main = view === 'cam' ? 'cam-thumb' : 'screen-thumb';
  const school = row.short_name?.trim() || row.organization?.trim();
  const photo = pictures(row.photo_hash) ?? pictures(row.logo_hash);
  const count =
    row.score !== undefined ? scoreText(row.score) : String(row.solved ?? 0);
  return (
    <li
      className={cn(
        'relative aspect-video overflow-hidden rounded-md border-2 bg-neutral-900 text-white',
        onAir
          ? 'border-red-600'
          : inPreview
            ? 'border-emerald-500'
            : 'border-transparent',
      )}
      data-team={row.user_id}
      data-state={why ?? 'live'}
      data-warmth={warmth ?? undefined}
      onPointerEnter={() => onHover.enter(row.user_id)}
      onPointerLeave={onHover.leave}
    >
      {photo ? (
        <img
          src={photo}
          alt=""
          className="absolute inset-0 size-full object-cover opacity-40"
        />
      ) : null}
      {plays ? (
        <Thumb
          url={feedUrl(relay, contestId, row.user_id, main)}
          token={token}
          live={live}
          className="absolute inset-0 size-full object-contain"
        />
      ) : null}
      {plays && view === 'both' ? (
        <Thumb
          url={feedUrl(relay, contestId, row.user_id, 'cam-thumb')}
          token={token}
          live={live}
          className="absolute bottom-7 right-1 aspect-video w-1/3 rounded-sm border border-white/40 object-cover"
        />
      ) : null}
      {why && why !== 'resting' ? (
        <span className="absolute inset-x-2 top-1/2 -translate-y-1/2 text-center text-xs text-white/80">
          {t(`studio.console.wall.why.${why}`)}
        </span>
      ) : null}
      <button
        type="button"
        className="absolute inset-0 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-4px] focus-visible:outline-white"
        aria-label={t('studio.console.wall.pick', { team: row.display_name })}
        onClick={() => onTeam(row)}
      />
      <span className="pointer-events-none absolute left-1 top-1 flex max-w-[70%] gap-1 text-xs">
        <span className="rounded bg-black/70 px-1.5 tabular-nums">
          {placeOf(row) ?? '–'}
        </span>
        {reason ? (
          <span
            className="min-w-0 truncate rounded bg-sky-700/90 px-1.5"
            title={reason}
            data-testid="wall-reason"
          >
            {reason}
          </span>
        ) : null}
      </span>
      {onAir ? (
        <span className="pointer-events-none absolute right-1 top-1 rounded bg-red-600 px-1.5 text-xs font-semibold">
          {t('studio.console.wall.onAir')}
        </span>
      ) : inPreview ? (
        <Button
          type="button"
          size="sm"
          className="absolute right-1 top-1 h-6 bg-red-600 px-2 text-xs text-white hover:bg-red-700"
          onClick={onTake}
          data-testid="wall-take"
        >
          {t('studio.console.take')}
        </Button>
      ) : why === 'resting' ? (
        <span className="pointer-events-none absolute right-1 top-1 rounded bg-black/70 px-1.5 text-xs text-white/80">
          {t('studio.console.wall.still')}
        </span>
      ) : null}
      <div className="pointer-events-none absolute inset-x-0 bottom-0 flex items-baseline gap-1.5 bg-gradient-to-t from-black/90 to-black/40 px-1.5 py-1 text-xs">
        <span className="min-w-0 flex-1 truncate font-semibold">
          {row.display_name}
        </span>
        {school && !row.display_name.startsWith(school) ? (
          <span className="max-w-[40%] truncate text-white/70">{school}</span>
        ) : null}
        {seat ? <span className="text-white/70">{seat}</span> : null}
        {warmth ? (
          <span
            className={cn(
              'size-2 shrink-0 self-center rounded-full',
              warmth === 'warm'
                ? 'bg-emerald-400'
                : 'border border-white/60 bg-transparent',
            )}
            title={t(`studio.console.wall.warmth.${warmth}`)}
            aria-label={t(`studio.console.wall.warmth.${warmth}`)}
            role="img"
            data-testid="wall-warmth"
          />
        ) : null}
        <span className="tabular-nums">{count}</span>
      </div>
    </li>
  );
});

/**
 * One small copy: plays while `live`, and when it stops keeps its last
 * frame drawn, so a tile past the cap still shows the team.
 */
function Thumb({
  url,
  token,
  live,
  className,
}: {
  url: string;
  token: FeedToken;
  live: boolean;
  className: string;
}) {
  const video = useRef<HTMLVideoElement>(null);
  const still = useRef<HTMLCanvasElement>(null);
  const [state, setState] = useState<FeedState>('connecting');
  const [kept, setKept] = useState(false);
  useEffect(() => {
    const el = video.current;
    if (!live || !el) return;
    setKept(false);
    const stop = playWhep(url, el, setState, token);
    return () => {
      const canvas = still.current;
      if (canvas && el.readyState >= 2 && el.videoWidth > 0) {
        canvas.width = el.videoWidth;
        canvas.height = el.videoHeight;
        canvas.getContext('2d')?.drawImage(el, 0, 0);
        setKept(true);
      }
      stop();
      setState('connecting');
    };
  }, [live, token, url]);
  // The video stays drawn even before it plays: a muted video the page
  // hides is never started. The kept frame lies over it until it plays.
  return (
    <>
      <video
        ref={video}
        muted
        autoPlay
        playsInline
        className={className}
        data-state={live ? state : 'resting'}
      />
      <canvas
        ref={still}
        className={cn(
          className,
          (!kept || (live && state === 'playing')) && 'invisible',
        )}
        aria-hidden
      />
    </>
  );
}
