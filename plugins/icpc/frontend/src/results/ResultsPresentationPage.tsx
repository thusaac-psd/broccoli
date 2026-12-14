import {
  RequestError,
  useApiClient,
  useServerTimeReached,
} from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { formatDateTime, useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  Button,
  Input,
  Label,
  NumberInput,
  PageLayout,
  PaginatedList,
  Skeleton,
  Switch,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useState,
} from 'react';
import { Link, useMatch, useSearchParams } from 'react-router';

import { useIcpcApi } from '../hooks/useIcpcApi';
import { useRevealFinalBoard } from '../hooks/useRevealFinalBoard';
import { AudienceScreen } from './AudienceScreen';
import {
  beatAbove,
  boardFingerprint,
  buildBeats,
  finalStandings,
  finalTally,
  medalFor,
  MEDALS,
  type Medals,
  pendingCells,
  type ResolverResponse,
  restingBeat,
  spotOf,
  type WireSpot,
} from './board';
import { PRESENTATION_ROUTE, scoreboardPath } from './links';
import { appliedOn, spotOfWire, wireSpot } from './on-air';
import { GoOnAirDialog, OnAirStatus } from './OnAirStatus';
import { PresenterConsole } from './PresenterConsole';
import {
  loadProgress,
  type PresentationSettings,
  saveProgress,
} from './progress';
import { AUDIENCE_PARAM, AUDIENCE_VALUE } from './show';
import { MEDAL_STYLE, medalDisc, type Seek, Stage } from './Stage';
import { presenterId, useOnAir } from './useOnAir';

/**
 * The results presentation: the awards-ceremony reveal of a frozen ICPC
 * board. The page previews the final standings and sets up the ceremony;
 * the ceremony itself runs on an audience screen for the projector, driven
 * from a presenter view, or on this screen alone. Contestants keep the
 * frozen board until the presenter publishes the final one at the end.
 */
export function ResultsPresentationPage() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const authReady = useAuthReady();
  const apiClient = useApiClient();
  const route = useMatch(PRESENTATION_ROUTE);
  const contestId = Number(route?.params.contestId);
  const validId = Number.isSafeInteger(contestId) && contestId > 0;
  const canManage = user?.permissions.includes(CONTEST_MANAGE) ?? false;
  const [params] = useSearchParams();
  const audience = params.get(AUDIENCE_PARAM) === AUDIENCE_VALUE;

  const contest = useQuery({
    queryKey: ['icpc-results-contest', contestId, viewerCacheKey(user)],
    enabled: authReady && validId && canManage && !audience,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET('/contests/{id}', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
  });

  if (authReady && canManage && validId && audience) {
    return <AudienceScreen contestId={contestId} />;
  }
  if (!authReady || (canManage && contest.isPending && validId)) {
    return (
      <div className="mx-auto max-w-3xl space-y-4 p-6">
        <Skeleton className="h-10 w-72" />
        <Skeleton className="h-48 w-full" />
      </div>
    );
  }
  if (!canManage) {
    return <Notice>{t('icpc.results.forbidden')}</Notice>;
  }
  if (!validId || contest.isError || contest.data?.contest_type !== 'icpc') {
    return <Notice>{t('icpc.results.notFound')}</Notice>;
  }
  return (
    <Presentation
      contestId={contestId}
      title={contest.data.title}
      schedule={{
        phase: contest.data.phase,
        startTime: contest.data.start_time,
        closesAt: contest.data.timeline.closes_at,
        pausedSince: contest.data.timeline.paused_since ?? null,
      }}
      onScheduleStale={contest.refetch}
    />
  );
}

/**
 * Where the contest stands, as the host reports it: the presentation opens
 * only once the contest has closed for its last contestant (`closesAt`, the
 * end moved by pauses and every contestant's own late start or extra time),
 * which is when the plugin's phase reads ended.
 */
interface Schedule {
  phase: 'unactivated' | 'upcoming' | 'running' | 'ended' | 'deactivated';
  startTime: string;
  closesAt: string;
  pausedSince: string | null;
}

/** How long after the contest closes the page asks for the board again. */
const RECHECK_AFTER_CLOSE_MS = 1000;

type Mode = 'console' | 'single';

function Presentation({
  contestId,
  title,
  schedule,
  onScheduleStale,
}: {
  contestId: number;
  title: string;
  schedule: Schedule;
  onScheduleStale: () => Promise<unknown>;
}) {
  const { t } = useTranslation();
  const api = useIcpcApi();
  const queryClient = useQueryClient();
  const [presenting, setPresenting] = useState<{
    beat: number;
    options: PresentationSettings;
    mode: Mode;
    live: boolean;
  } | null>(null);
  // The setup reads saved progress afresh after each presentation.
  const [round, setRound] = useState(0);
  const resolver = useQuery({
    queryKey: ['icpc-resolver', contestId],
    queryFn: () => api.getResolver(contestId),
    // Never change the board under a running presentation.
    enabled: presenting === null,
    staleTime: Infinity,
    retry: (count, error) =>
      !(error instanceof RequestError && error.status === 409) && count < 2,
  });
  const [publish, publishDialog] = useRevealFinalBoard(contestId, () =>
    resolver.refetch(),
  );

  // Refused before the contest closed: check again once it should have,
  // reading the schedule afresh too, since a pause or an extension moves it.
  const refusedBeforeEnd =
    resolver.error instanceof RequestError &&
    resolver.error.code === 'icpc.REVEAL_BEFORE_END';
  const closed = useServerTimeReached(
    refusedBeforeEnd && schedule.pausedSince === null
      ? Date.parse(schedule.closesAt) + RECHECK_AFTER_CLOSE_MS
      : null,
  );
  const { refetch } = resolver;
  useEffect(() => {
    if (closed) void onScheduleStale().then(() => refetch());
  }, [closed, onScheduleStale, refetch]);

  let body: ReactNode;
  let meta: ReactNode = null;
  if (resolver.isPending) {
    body = <Skeleton className="h-96 w-full" />;
  } else if (resolver.isError) {
    const code =
      resolver.error instanceof RequestError ? resolver.error.code : '';
    body =
      code === 'icpc.REVEAL_BEFORE_END' ? (
        <NotClosed schedule={schedule} />
      ) : code === 'icpc.NO_FREEZE_TO_REVEAL' ? (
        <Empty
          title={t('icpc.results.check.noFreeze')}
          detail={t('icpc.results.check.noFreezeDetail')}
        />
      ) : (
        <Empty
          title={t('icpc.results.loadFailed')}
          action={
            <Button variant="outline" onClick={() => void resolver.refetch()}>
              {t('icpc.results.retry')}
            </Button>
          }
        />
      );
  } else {
    const data = resolver.data;
    const pending = pendingCells(data);
    meta = (
      <>
        <Chip>
          {t('icpc.results.meta.toReveal', {
            cells: pending.cells,
            teams: pending.teams,
          })}
        </Chip>
        <Chip>
          {data.revealed
            ? t('icpc.results.meta.published')
            : t('icpc.results.meta.frozen')}
        </Chip>
      </>
    );
    body = (
      <Setup
        key={round}
        contestId={contestId}
        data={data}
        refreshing={resolver.isFetching}
        onRefresh={() => void resolver.refetch()}
        onPresent={(beat, options, mode, live) =>
          setPresenting({ beat, options, mode, live })
        }
      />
    );
  }

  const revealed = resolver.data?.revealed ?? true;
  return (
    <PageLayout
      pageId="icpc-results"
      back={{
        label: t('icpc.results.backToScoreboard'),
        link: <Link to={scoreboardPath(contestId)} />,
      }}
      title={t('icpc.results.title')}
      subtitle={
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-medium text-foreground">{title}</span>
          {meta}
        </div>
      }
      actions={
        resolver.isSuccess &&
        !revealed && (
          <Button variant="outline" size="sm" onClick={publish}>
            {t('icpc.scoreboard.reveal')}
          </Button>
        )
      }
    >
      {publishDialog}
      {body}
      {presenting !== null && resolver.data && (
        <PresentationStage
          contestId={contestId}
          title={title}
          data={resolver.data}
          startBeat={presenting.beat}
          options={presenting.options}
          mode={presenting.mode}
          live={presenting.live}
          onAdopt={(pinned) =>
            queryClient.setQueryData(['icpc-resolver', contestId], pinned)
          }
          onExit={() => {
            setPresenting(null);
            setRound((r) => r + 1);
            // The setup shows whether the ceremony is on the stream now.
            void resolver.refetch();
          }}
          onPublish={publish}
        />
      )}
    </PageLayout>
  );
}

function defaultOptions(teams: number): PresentationSettings {
  const each = teams >= 24 ? 4 : Math.max(1, Math.floor(teams / 6));
  const medals = { gold: each, silver: each, bronze: each };
  return {
    medals,
    honourFirstSolves: false,
    startAt: Math.min(teams, Math.max(25, 3 * each + 10)),
  };
}

/** The audience window's name, so opening it again reuses the window. */
const audienceWindowName = (contestId: number) =>
  `icpc-results-audience-${contestId}`;

/**
 * Opens the audience screen, or brings back the one already open without
 * reloading it, so the projector never blinks mid-ceremony. False if the
 * browser refused the window.
 */
function openAudienceScreen(contestId: number): boolean {
  // An empty address finds the window by its name and leaves it as it is;
  // only a window just created is still blank and needs the page.
  const opened = window.open(
    '',
    audienceWindowName(contestId),
    'popup,width=1280,height=720',
  );
  if (!opened) return false;
  let blank = true;
  try {
    blank = opened.location.href === 'about:blank';
  } catch {
    // A window on another origin is not ours to read: replace it.
  }
  if (blank) {
    const url = new URL(window.location.href);
    url.search = '';
    url.searchParams.set(AUDIENCE_PARAM, AUDIENCE_VALUE);
    opened.location.href = url.toString();
  }
  opened.focus();
  return true;
}

function Setup({
  contestId,
  data,
  refreshing,
  onRefresh,
  onPresent,
}: {
  contestId: number;
  data: ResolverResponse;
  refreshing: boolean;
  onRefresh: () => void;
  onPresent: (
    beat: number,
    options: PresentationSettings,
    mode: Mode,
    live: boolean,
  ) => void;
}) {
  const { t } = useTranslation();
  const teams = data.teams.length;
  const fingerprint = useMemo(() => boardFingerprint(data), [data]);
  const [saved, setSaved] = useState(() =>
    loadProgress(contestId, fingerprint),
  );
  const [options, setOptions] = useState(
    () => saved?.options ?? defaultOptions(teams),
  );
  const [blocked, setBlocked] = useState(false);
  // Off the stream unless the presenter puts it there.
  const [live, setLive] = useState(false);
  const tally = useMemo(() => finalTally(data), [data]);
  const standings = useMemo(() => finalStandings(data), [data]);

  const update = (patch: Partial<PresentationSettings>) => {
    const nextOptions = { ...options, ...patch };
    setOptions(nextOptions);
    saveProgress(contestId, {
      fingerprint,
      spot: saved?.spot ?? { at: 'start' },
      options: nextOptions,
    });
  };
  const setMedal = (kind: keyof Medals, raw: string) => {
    const value = Math.max(0, Math.min(teams, Math.floor(Number(raw) || 0)));
    update({ medals: { ...options.medals, [kind]: value } });
  };

  const begin = (mode: Mode, from: 'start' | 'saved') => {
    if (mode === 'console' && !openAudienceScreen(contestId)) {
      setBlocked(true);
      return;
    }
    setBlocked(false);
    const beats = buildBeats(data.steps, tally, options);
    const ceremony = data.ceremony;
    if (ceremony && ceremony.presenter === presenterId(contestId)) {
      // This window drives the stream: it reopens where the stream is.
      onPresent(
        restingBeat(beats, spotOfWire(ceremony.spot)),
        options,
        mode,
        true,
      );
    } else if (from === 'saved' && saved) {
      onPresent(restingBeat(beats, saved.spot), options, mode, live);
    } else {
      // Start just before the cursor reaches the first place shown live.
      onPresent(
        beatAbove(beats, data.steps, options.startAt) - 1,
        options,
        mode,
        live,
      );
    }
    if (mode === 'single') enterFullscreen();
  };
  const resumable = saved !== null && saved.spot.at !== 'start';

  return (
    <div className="space-y-6">
      {data.judging && (
        <div
          role="status"
          className="flex flex-wrap items-center gap-3 rounded-md bg-amber-500/10 px-4 py-3 text-sm text-amber-900 dark:text-amber-200"
        >
          <span className="min-w-0 flex-1">
            <span className="font-medium">
              {t('icpc.results.check.judging')}
            </span>{' '}
            {t('icpc.results.check.judgingDetail')}
          </span>
          <Button
            size="sm"
            variant="outline"
            onClick={onRefresh}
            disabled={refreshing}
          >
            {t('icpc.results.check.again')}
          </Button>
        </div>
      )}
      {data.ceremony && (
        <OnStream
          contestId={contestId}
          changed={data.ceremony.board_changed}
          onStopped={onRefresh}
        />
      )}

      <div className="grid gap-x-10 gap-y-8 lg:grid-cols-[minmax(0,1fr)_16rem]">
        <aside className="space-y-6 lg:order-2 lg:sticky lg:top-6 lg:self-start">
          <fieldset className="space-y-2">
            <legend className="text-sm font-medium">
              {t('icpc.results.options.medals')}
            </legend>
            <div className="grid grid-cols-3 gap-2">
              {MEDALS.map((kind) => (
                <Label
                  key={kind}
                  className="flex flex-col gap-1 text-xs font-normal text-muted-foreground"
                >
                  <span className="flex items-center gap-1.5">
                    <span
                      className="h-2.5 w-2.5 rounded-full"
                      style={{ background: MEDAL_STYLE[kind].face }}
                      aria-hidden="true"
                    />
                    {t(`icpc.results.options.${kind}`)}
                  </span>
                  <NumberInput
                    integer
                    min={0}
                    max={teams}
                    value={options.medals[kind]}
                    onChange={(v) => setMedal(kind, String(v ?? 0))}
                    className="h-8"
                  />
                </Label>
              ))}
            </div>
          </fieldset>

          <div className="space-y-1.5">
            <Label htmlFor="icpc-start-at" className="text-sm font-medium">
              {t('icpc.results.options.startAt')}
            </Label>
            <div className="flex items-center gap-2 text-sm text-muted-foreground">
              <NumberInput
                id="icpc-start-at"
                integer
                min={1}
                max={teams}
                value={options.startAt}
                onChange={(v) =>
                  update({
                    startAt: Math.max(1, Math.min(teams, v ?? 1)),
                  })
                }
                className="h-8 w-24"
              />
              {t('icpc.results.options.ofTeams', { teams })}
            </div>
          </div>

          <Label className="flex items-center justify-between gap-3 text-sm font-medium">
            <span id="icpc-first-solves">
              {t('icpc.results.options.firstSolves')}
            </span>
            <Switch
              aria-labelledby="icpc-first-solves"
              checked={options.honourFirstSolves}
              onCheckedChange={(on) => update({ honourFirstSolves: on })}
            />
          </Label>

          <div className="space-y-1">
            <Label className="flex items-center justify-between gap-3 text-sm font-medium">
              <span id="icpc-on-stream">{t('icpc.results.onAir.option')}</span>
              <Switch
                aria-labelledby="icpc-on-stream"
                checked={live}
                onCheckedChange={setLive}
              />
            </Label>
            <p className="text-xs text-muted-foreground">
              {t('icpc.results.onAir.optionDetail')}
            </p>
          </div>

          <div className="space-y-2 border-t pt-6">
            <Button
              className="w-full"
              onClick={() => begin('console', resumable ? 'saved' : 'start')}
              disabled={teams === 0}
            >
              {resumable
                ? t('icpc.results.present.resumeAudience')
                : t('icpc.results.present.audience')}
            </Button>
            <p className="text-xs text-muted-foreground">
              {t('icpc.results.present.audienceHint')}
            </p>
            {blocked && (
              <p role="alert" className="text-xs text-destructive">
                {t('icpc.results.present.blocked')}
              </p>
            )}
            <Button
              className="w-full"
              variant="outline"
              onClick={() => begin('single', resumable ? 'saved' : 'start')}
              disabled={teams === 0}
            >
              {t('icpc.results.present.here')}
            </Button>
            {resumable && (
              <button
                type="button"
                className="w-full pt-1 text-center text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
                onClick={() => {
                  saveProgress(contestId, {
                    fingerprint,
                    spot: { at: 'start' },
                    options,
                  });
                  setSaved(null);
                }}
              >
                {t('icpc.results.present.restart')}
              </button>
            )}
          </div>
        </aside>

        <StandingsPreview
          data={data}
          standings={standings}
          medals={options.medals}
          startAt={options.startAt}
        />
      </div>
    </div>
  );
}

const PREVIEW_PAGE = 50;

/**
 * The final standings the ceremony ends on, for the organizer to check
 * before anyone sees them: medals and the first place revealed live follow
 * the settings as they change. Paged and searchable, for a board of any
 * size.
 */
function StandingsPreview({
  data,
  standings,
  medals,
  startAt,
}: {
  data: ResolverResponse;
  standings: ReturnType<typeof finalStandings>;
  medals: Medals;
  startAt: number;
}) {
  const { t, locale } = useTranslation();
  const [query, setQuery] = useState('');
  const needle = query.trim().toLocaleLowerCase(locale);
  const rows = useMemo(
    () =>
      standings
        .map((standing, position) => ({ ...standing, position }))
        .filter(
          ({ team }) =>
            !needle ||
            data.teams[team].display_name
              .toLocaleLowerCase(locale)
              .includes(needle) ||
            data.teams[team].username
              .toLocaleLowerCase(locale)
              .includes(needle),
        ),
    [standings, needle, data.teams, locale],
  );
  const showLine = !needle && startAt < standings.length;

  return (
    <section className="min-w-0 space-y-3 lg:order-1">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="flex items-center gap-2 text-base font-semibold">
          {t('icpc.results.preview.title')}
          <span className="rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-muted-foreground">
            {t('icpc.results.preview.private')}
          </span>
        </h2>
        <Input
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={t('icpc.results.jump.placeholder')}
          aria-label={t('icpc.results.jump.placeholder')}
          className="h-8 w-56"
        />
      </div>
      {rows.length === 0 ? (
        <p className="py-8 text-center text-sm text-muted-foreground">
          {t('icpc.results.jump.none')}
        </p>
      ) : (
        <PaginatedList key={needle} items={rows} pageSize={PREVIEW_PAGE}>
          {(page) => (
            <div className="max-h-[min(70vh,44rem)] overflow-y-auto rounded-md border">
              <table className="w-full text-sm">
                <thead className="sticky top-0 z-[1] border-b bg-background text-xs text-muted-foreground">
                  <tr>
                    <th className="w-12 py-2 text-center font-medium">
                      {t('icpc.scoreboard.header.rank')}
                    </th>
                    <th className="py-2 text-left font-medium">
                      {t('icpc.scoreboard.header.team')}
                    </th>
                    <th className="w-12 py-2 text-center font-medium">
                      {t('icpc.results.header.solved')}
                    </th>
                    <th className="w-16 py-2 text-center font-medium">
                      {t('icpc.scoreboard.header.penalty')}
                    </th>
                    <th className="w-20 whitespace-nowrap py-2 pr-3 text-right font-medium">
                      {t('icpc.results.preview.change')}
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {page.map((row) => (
                    <StandingRow
                      key={row.team}
                      name={data.teams[row.team].display_name}
                      username={data.teams[row.team].username}
                      rank={row.rank}
                      medal={medalFor(row.rank, row.score.solved, medals)}
                      solved={row.score.solved}
                      penalty={row.score.penalty}
                      climbed={row.frozenPosition - row.position}
                      lineAbove={showLine && row.position === startAt}
                    />
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </PaginatedList>
      )}
    </section>
  );
}

function StandingRow({
  name,
  username,
  rank,
  medal,
  solved,
  penalty,
  climbed,
  lineAbove,
}: {
  name: string;
  username: string;
  rank: number;
  medal: ReturnType<typeof medalFor>;
  solved: number;
  penalty: number;
  climbed: number;
  lineAbove: boolean;
}) {
  const { t } = useTranslation();
  return (
    <>
      {lineAbove && (
        <tr>
          <td colSpan={5} className="pt-3 pb-1">
            <div className="flex items-center gap-3 text-xs font-medium text-sky-700 dark:text-sky-300">
              <span className="h-px flex-1 bg-sky-500/40" />
              {t('icpc.results.preview.liveLine')}
              <span className="h-px flex-1 bg-sky-500/40" />
            </div>
          </td>
        </tr>
      )}
      <tr className="border-b border-border/60 last:border-0">
        <td className="py-1.5 text-center">
          {medal ? (
            <span
              className="inline-flex h-6 w-6 items-center justify-center rounded-full text-xs font-bold"
              style={medalDisc(medal)}
            >
              {rank}
            </span>
          ) : (
            <span className="font-mono tabular-nums text-muted-foreground">
              {rank}
            </span>
          )}
        </td>
        <td className="max-w-0 py-1.5">
          <span className="block truncate font-medium" title={username}>
            {name}
          </span>
        </td>
        <td className="py-1.5 text-center font-mono font-semibold tabular-nums">
          {solved}
        </td>
        <td className="py-1.5 text-center font-mono tabular-nums text-muted-foreground">
          {penalty}
        </td>
        <td
          className={cn(
            'py-1.5 pr-3 text-right font-mono text-xs tabular-nums',
            climbed > 0
              ? 'text-emerald-700 dark:text-emerald-400'
              : 'text-muted-foreground',
          )}
        >
          {climbed > 0
            ? t('icpc.results.preview.up', { places: climbed })
            : climbed < 0
              ? t('icpc.results.preview.down', { places: -climbed })
              : t('icpc.results.preview.same')}
        </td>
      </tr>
    </>
  );
}

function enterFullscreen() {
  // Full screen is a nicety: a browser that refuses still presents in the
  // window.
  void document.documentElement.requestFullscreen?.().catch(() => {});
}

function PresentationStage({
  contestId,
  title,
  data,
  startBeat,
  options,
  mode,
  live,
  onAdopt,
  onExit,
  onPublish,
}: {
  contestId: number;
  title: string;
  data: ResolverResponse;
  startBeat: number;
  options: PresentationSettings;
  mode: Mode;
  /** Whether presses go to the stream from the first. */
  live: boolean;
  /** Shows `data` in place of the board loaded: the one the stream pinned. */
  onAdopt: (data: ResolverResponse) => void;
  onExit: () => void;
  onPublish: () => void;
}) {
  const beats = useMemo(
    () => buildBeats(data.steps, finalTally(data), options),
    [data, options],
  );
  const fingerprint = useMemo(() => boardFingerprint(data), [data]);
  const [beat, setBeat] = useState(startBeat);
  const onBeat = useCallback(
    (next: number) => {
      setBeat(next);
      saveProgress(contestId, {
        fingerprint,
        spot: spotOf(beats, next),
        options,
      });
    },
    [contestId, fingerprint, beats, options],
  );
  // The stream follows every press, through the server.
  const spot = useMemo(() => wireSpot(beats, beat), [beats, beat]);
  const [seek, setSeek] = useState<Seek | null>(null);
  const seekTo = useCallback((to: number) => {
    setSeek((was) => ({ beat: to, id: (was?.id ?? 0) + 1 }));
  }, []);
  const onMeet = useCallback(
    (at: WireSpot, pinned: ResolverResponse) => {
      // The stream's board, which a rejudge since this window loaded may
      // have left different from the one shown here.
      onAdopt(pinned);
      const theirs = buildBeats(pinned.steps, finalTally(pinned), options);
      const to = restingBeat(theirs, spotOfWire(at));
      seekTo(to);
      return wireSpot(theirs, to);
    },
    [onAdopt, options, seekTo],
  );
  const onAir = useOnAir({
    contestId,
    data,
    medals: options.medals,
    spot,
    live,
    onMeet,
  });
  // Where a ceremony opens: going on air past it shows every step between
  // at once, so the presenter confirms it first.
  const opening = useMemo(
    () => beatAbove(beats, data.steps, options.startAt) - 1,
    [beats, data.steps, options.startAt],
  );
  const total = data.steps.length;
  const shown = appliedOn(spot, total);
  const ahead = shown > appliedOn(wireSpot(beats, opening), total);
  const [confirming, setConfirming] = useState(false);
  // Back at the opening, the press that goes on air waits for the window
  // to show it.
  const [fromOpening, setFromOpening] = useState(false);
  const { goOnAir } = onAir;
  useEffect(() => {
    if (fromOpening && beat === opening) {
      setFromOpening(false);
      goOnAir();
    }
  }, [fromOpening, beat, opening, goOnAir]);
  const controls = useMemo(
    () => ({
      ...onAir,
      goOnAir: () => (ahead ? setConfirming(true) : goOnAir()),
    }),
    [onAir, ahead, goOnAir],
  );
  const confirmDialog = (
    <GoOnAirDialog
      open={confirming}
      shown={shown}
      total={total}
      onClose={() => setConfirming(false)}
      onHere={() => {
        setConfirming(false);
        goOnAir();
      }}
      onOpening={() => {
        setConfirming(false);
        seekTo(opening);
        setFromOpening(true);
      }}
    />
  );
  const exit = () => {
    if (document.fullscreenElement) void document.exitFullscreen();
    // A write on its way lands before the setup reads the stream.
    void onAir.settled().then(onExit);
  };
  return mode === 'console' ? (
    <PresenterConsole
      contestId={contestId}
      data={data}
      beats={beats}
      medals={options.medals}
      title={title}
      initialBeat={startBeat}
      revealed={data.revealed}
      onBeat={onBeat}
      seek={seek}
      onAir={
        <>
          <OnAirStatus controls={controls} steps={total} />
          {confirmDialog}
        </>
      }
      onReopen={() => void openAudienceScreen(contestId)}
      onExit={exit}
      onPublish={onPublish}
    />
  ) : (
    <>
      <Stage
        data={data}
        beats={beats}
        medals={options.medals}
        title={title}
        initialBeat={startBeat}
        revealed={data.revealed}
        onBeat={onBeat}
        seek={seek}
        onExit={exit}
        onPublish={onPublish}
      />
      {/* The audience sees this screen: only trouble shows. */}
      <div className="fixed bottom-4 left-4 z-50">
        <OnAirStatus controls={controls} steps={total} quiet />
      </div>
    </>
  );
}

/**
 * A ceremony is on the stream. Its board stays as it started even if the
 * board changes (a rejudge); taking it off lets the next start reveal the
 * board as it stands.
 */
function OnStream({
  contestId,
  changed,
  onStopped,
}: {
  contestId: number;
  changed: boolean;
  onStopped: () => void;
}) {
  const { t } = useTranslation();
  const api = useIcpcApi();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const stop = async () => {
    setBusy(true);
    setFailed(false);
    try {
      const result = await api.writeCeremony(contestId, {
        action: 'stop',
        presenter: presenterId(contestId),
        take_over: true,
      });
      if (!result.settled) throw new Error(result.outcome);
      onStopped();
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div
      role="status"
      className={cn(
        'flex flex-wrap items-center gap-3 rounded-md px-4 py-3 text-sm',
        changed
          ? 'bg-amber-500/10 text-amber-900 dark:text-amber-200'
          : 'bg-red-500/10 text-red-900 dark:text-red-200',
      )}
    >
      <span className="min-w-0 flex-1">
        <span className="font-medium">
          {changed
            ? t('icpc.results.onAir.boardChanged')
            : t('icpc.results.onAir.onStream')}
        </span>{' '}
        {changed
          ? t('icpc.results.onAir.boardChangedDetail')
          : t('icpc.results.onAir.onStreamDetail')}
        {failed && (
          <span className="block">{t('icpc.results.onAir.stopFailed')}</span>
        )}
      </span>
      <Button
        size="sm"
        variant="outline"
        onClick={() => void stop()}
        disabled={busy}
      >
        {t('icpc.results.onAir.stop')}
      </Button>
    </div>
  );
}

/**
 * Why the presentation is not open yet, from where the contest stands: not
 * started, paused, or running until it closes for its last contestant.
 */
function NotClosed({ schedule }: { schedule: Schedule }) {
  const { t, locale } = useTranslation();
  const at = (iso: string) => formatDateTime(Date.parse(iso), locale);
  const closes = at(schedule.closesAt);
  if (schedule.phase === 'unactivated' || schedule.phase === 'upcoming') {
    return (
      <Empty
        title={t('icpc.results.check.notStarted')}
        detail={t('icpc.results.check.notStartedDetail', {
          start: at(schedule.startTime),
          end: closes,
        })}
      />
    );
  }
  if (schedule.pausedSince !== null) {
    return (
      <Empty
        title={t('icpc.results.check.paused')}
        detail={t('icpc.results.check.pausedDetail')}
      />
    );
  }
  return (
    <Empty
      title={t('icpc.results.check.notEnded')}
      detail={t('icpc.results.check.notEndedDetail', { end: closes })}
    />
  );
}

function Chip({ children }: { children: ReactNode }) {
  return (
    <span className="rounded-full bg-muted px-2.5 py-0.5 text-xs">
      {children}
    </span>
  );
}

function Empty({
  title,
  detail,
  action,
}: {
  title: string;
  detail?: string;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center gap-3 rounded-lg border border-dashed px-6 py-16 text-center">
      <p className="text-base font-medium">{title}</p>
      {detail && (
        <p className="max-w-md text-sm text-muted-foreground">{detail}</p>
      )}
      {action}
    </div>
  );
}

function Notice({ children }: { children: ReactNode }) {
  return (
    <p role="alert" className="p-6 text-sm text-muted-foreground">
      {children}
    </p>
  );
}
