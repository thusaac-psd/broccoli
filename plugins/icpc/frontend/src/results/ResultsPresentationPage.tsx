import { RequestError, useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { formatDateTime, useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, Input, Label, Skeleton, Switch } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery } from '@tanstack/react-query';
import { type ReactNode, useCallback, useMemo, useState } from 'react';
import { Link, useMatch } from 'react-router';

import { useIcpcApi } from '../hooks/useIcpcApi';
import { useRevealFinalBoard } from '../hooks/useRevealFinalBoard';
import {
  beatAbove,
  buildBeats,
  finalFirstSolves,
  MEDALS,
  type Medals,
  pendingCells,
  type ResolverResponse,
} from './board';
import { PRESENTATION_ROUTE, scoreboardPath } from './links';
import {
  loadProgress,
  type PresentationSettings,
  saveProgress,
} from './progress';
import { Stage } from './Stage';

/**
 * The results presentation: the awards-ceremony reveal of a frozen ICPC
 * board. The page is the presenter's checklist (is the contest over, is
 * judging done, what will the ceremony honour); the presentation itself
 * takes the whole screen. Contestants keep the frozen board until the
 * presenter publishes the final one at the end.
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

  const contest = useQuery({
    queryKey: ['icpc-results-contest', contestId, viewerCacheKey(user)],
    enabled: authReady && validId && canManage,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET('/contests/{id}', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
  });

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
      endTime={contest.data.end_time}
    />
  );
}

function Presentation({
  contestId,
  title,
  endTime,
}: {
  contestId: number;
  title: string;
  endTime: string;
}) {
  const { t, locale } = useTranslation();
  const api = useIcpcApi();
  const [presenting, setPresenting] = useState<{
    beat: number;
    options: PresentationSettings;
  } | null>(null);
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

  const back = (
    <Link
      to={scoreboardPath(contestId)}
      className="text-sm text-muted-foreground hover:text-foreground"
    >
      {t('icpc.results.backToScoreboard')}
    </Link>
  );

  let body: ReactNode;
  if (resolver.isPending) {
    body = <Skeleton className="h-64 w-full" />;
  } else if (resolver.isError) {
    const code =
      resolver.error instanceof RequestError ? resolver.error.code : '';
    body = (
      <Status
        items={[
          code === 'icpc.REVEAL_BEFORE_END'
            ? {
                tone: 'wait',
                title: t('icpc.results.check.notEnded'),
                detail: t('icpc.results.check.notEndedDetail', {
                  end: formatDateTime(Date.parse(endTime), locale),
                }),
              }
            : code === 'icpc.NO_FREEZE_TO_REVEAL'
              ? {
                  tone: 'wait',
                  title: t('icpc.results.check.noFreeze'),
                  detail: t('icpc.results.check.noFreezeDetail'),
                }
              : {
                  tone: 'warn',
                  title: t('icpc.results.loadFailed'),
                  detail: '',
                  action: (
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void resolver.refetch()}
                    >
                      {t('icpc.results.retry')}
                    </Button>
                  ),
                },
        ]}
      />
    );
  } else {
    body = (
      <Setup
        contestId={contestId}
        data={resolver.data}
        refreshing={resolver.isFetching}
        onRefresh={() => void resolver.refetch()}
        onPresent={(beat, options) => setPresenting({ beat, options })}
        onPublish={publish}
      />
    );
  }

  return (
    <div className="mx-auto max-w-3xl space-y-6 p-6">
      {publishDialog}
      <div className="space-y-2">
        {back}
        <h1 className="text-2xl font-bold tracking-tight">
          {t('icpc.results.title')}
        </h1>
        <p className="text-sm text-muted-foreground">
          {t('icpc.results.intro', { contest: title })}
        </p>
      </div>
      {body}
      {presenting !== null && resolver.data && (
        <PresentationStage
          contestId={contestId}
          title={title}
          data={resolver.data}
          startBeat={presenting.beat}
          options={presenting.options}
          onExit={() => setPresenting(null)}
          onPublish={publish}
        />
      )}
    </div>
  );
}

const fingerprint = (data: ResolverResponse) =>
  `${data.frozen_since_ms}:${data.teams.length}:${data.steps.length}`;

function defaultOptions(teams: number): PresentationSettings {
  const each = teams >= 24 ? 4 : Math.max(1, Math.floor(teams / 6));
  const medals = { gold: each, silver: each, bronze: each };
  return {
    medals,
    honourFirstSolves: true,
    startAt: Math.min(teams, Math.max(25, 3 * each + 10)),
  };
}

function Setup({
  contestId,
  data,
  refreshing,
  onRefresh,
  onPresent,
  onPublish,
}: {
  contestId: number;
  data: ResolverResponse;
  refreshing: boolean;
  onRefresh: () => void;
  onPresent: (beat: number, options: PresentationSettings) => void;
  onPublish: () => void;
}) {
  const { t } = useTranslation();
  const teams = data.teams.length;
  const saved = loadProgress(contestId, fingerprint(data));
  const [options, setOptions] = useState(
    () => saved?.options ?? defaultOptions(teams),
  );
  const pending = pendingCells(data);
  const firstSolves = useMemo(() => finalFirstSolves(data), [data]);

  const update = (patch: Partial<PresentationSettings>) => {
    const nextOptions = { ...options, ...patch };
    setOptions(nextOptions);
    saveProgress(contestId, {
      fingerprint: fingerprint(data),
      beat: saved?.beat ?? -1,
      options: nextOptions,
    });
  };
  const setMedal = (kind: keyof Medals, raw: string) => {
    const value = Math.max(0, Math.min(teams, Math.floor(Number(raw) || 0)));
    update({ medals: { ...options.medals, [kind]: value } });
  };

  const start = () => {
    const beats = buildBeats(data.steps, firstSolves, options);
    // Start just before the cursor reaches the first place shown live.
    onPresent(beatAbove(beats, data.steps, options.startAt) - 1, options);
    enterFullscreen();
  };
  const resume = () => {
    if (!saved) return;
    onPresent(saved.beat, saved.options);
    enterFullscreen();
  };

  return (
    <div className="space-y-6">
      <Status
        items={[
          {
            tone: 'ok',
            title: t('icpc.results.check.ended'),
            detail: t('icpc.results.check.pending', {
              cells: pending.cells,
              teams: pending.teams,
            }),
          },
          data.judging
            ? {
                tone: 'warn',
                title: t('icpc.results.check.judging'),
                detail: t('icpc.results.check.judgingDetail'),
                action: (
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={onRefresh}
                    disabled={refreshing}
                  >
                    {t('icpc.results.check.again')}
                  </Button>
                ),
              }
            : {
                tone: 'ok',
                title: t('icpc.results.check.judged'),
                detail: '',
              },
          data.revealed
            ? {
                tone: 'ok',
                title: t('icpc.results.check.published'),
                detail: t('icpc.results.check.publishedDetail'),
              }
            : {
                tone: 'info',
                title: t('icpc.results.check.frozen'),
                detail: t('icpc.results.check.frozenDetail'),
              },
        ]}
      />

      <section className="space-y-5 rounded-lg border p-5">
        <h2 className="text-base font-semibold">
          {t('icpc.results.options.title')}
        </h2>

        <fieldset className="space-y-2">
          <legend className="text-sm font-medium">
            {t('icpc.results.options.medals')}
          </legend>
          <p className="text-xs text-muted-foreground">
            {t('icpc.results.options.medalsHint')}
          </p>
          <div className="flex flex-wrap gap-4">
            {MEDALS.map((kind) => (
              <Label
                key={kind}
                className="flex items-center gap-2 text-sm font-normal"
              >
                <span
                  className={cn(
                    'h-3 w-3 rounded-full',
                    kind === 'gold' && 'bg-[#E5B83B]',
                    kind === 'silver' && 'bg-[#C3CAD3]',
                    kind === 'bronze' && 'bg-[#CD8A4E]',
                  )}
                  aria-hidden="true"
                />
                {t(`icpc.results.options.${kind}`)}
                <Input
                  type="number"
                  min={0}
                  max={teams}
                  value={options.medals[kind]}
                  onChange={(e) => setMedal(kind, e.target.value)}
                  className="h-8 w-20"
                />
              </Label>
            ))}
          </div>
        </fieldset>

        <div className="space-y-2">
          <Label htmlFor="icpc-start-at" className="text-sm font-medium">
            {t('icpc.results.options.startAt')}
          </Label>
          <div className="flex items-center gap-2 text-sm">
            <Input
              id="icpc-start-at"
              type="number"
              min={1}
              max={teams}
              value={options.startAt}
              onChange={(e) =>
                update({
                  startAt: Math.max(
                    1,
                    Math.min(teams, Math.floor(Number(e.target.value) || 1)),
                  ),
                })
              }
              className="h-8 w-24"
            />
            <span className="text-muted-foreground">
              {t('icpc.results.options.ofTeams', { teams })}
            </span>
          </div>
          <p className="text-xs text-muted-foreground">
            {options.startAt >= teams
              ? t('icpc.results.options.startAtAll')
              : t('icpc.results.options.startAtHint', {
                  places: options.startAt,
                  below: teams - options.startAt,
                })}
          </p>
        </div>

        <Label className="flex items-start gap-3 text-sm font-normal">
          <Switch
            aria-labelledby="icpc-first-solves"
            checked={options.honourFirstSolves}
            onCheckedChange={(on) => update({ honourFirstSolves: on })}
            className="mt-0.5"
          />
          <span>
            <span id="icpc-first-solves" className="font-medium">
              {t('icpc.results.options.firstSolves')}
            </span>
            <span className="block text-xs text-muted-foreground">
              {t('icpc.results.options.firstSolvesHint')}
            </span>
          </span>
        </Label>

        <div className="flex flex-wrap items-center gap-3 border-t pt-5">
          <Button onClick={start} disabled={teams === 0}>
            {t('icpc.results.start')}
          </Button>
          {saved && saved.beat >= 0 && (
            <Button variant="outline" onClick={resume}>
              {t('icpc.results.resume')}
            </Button>
          )}
          <p className="basis-full text-xs text-muted-foreground">
            {t('icpc.results.startHint')}
          </p>
        </div>
      </section>

      {!data.revealed && (
        <section className="flex flex-wrap items-center justify-between gap-4 rounded-lg border p-5">
          <div className="space-y-1">
            <h2 className="text-base font-semibold">
              {t('icpc.results.publish.title')}
            </h2>
            <p className="text-sm text-muted-foreground">
              {t('icpc.results.publish.detail')}
            </p>
          </div>
          <Button variant="outline" onClick={onPublish}>
            {t('icpc.results.publish.action')}
          </Button>
        </section>
      )}
    </div>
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
  onExit,
  onPublish,
}: {
  contestId: number;
  title: string;
  data: ResolverResponse;
  startBeat: number;
  options: PresentationSettings;
  onExit: () => void;
  onPublish: () => void;
}) {
  const beats = useMemo(
    () => buildBeats(data.steps, finalFirstSolves(data), options),
    [data, options],
  );
  const onBeat = useCallback(
    (beat: number) =>
      saveProgress(contestId, {
        fingerprint: fingerprint(data),
        beat,
        options,
      }),
    [contestId, data, options],
  );
  return (
    <Stage
      data={data}
      beats={beats}
      medals={options.medals}
      title={title}
      initialBeat={startBeat}
      revealed={data.revealed}
      onBeat={onBeat}
      onExit={() => {
        if (document.fullscreenElement) void document.exitFullscreen();
        onExit();
      }}
      onPublish={onPublish}
    />
  );
}

type Tone = 'ok' | 'warn' | 'wait' | 'info';

function Status({
  items,
}: {
  items: { tone: Tone; title: string; detail: string; action?: ReactNode }[];
}) {
  return (
    <ul className="divide-y rounded-lg border">
      {items.map((item) => (
        <li key={item.title} className="flex items-start gap-3 p-4">
          <StatusIcon tone={item.tone} />
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-sm font-medium">{item.title}</p>
            {item.detail && (
              <p className="text-sm text-muted-foreground">{item.detail}</p>
            )}
          </div>
          {item.action}
        </li>
      ))}
    </ul>
  );
}

function StatusIcon({ tone }: { tone: Tone }) {
  const path =
    tone === 'ok'
      ? 'M20 6 9 17l-5-5'
      : tone === 'warn'
        ? 'M12 9v4M12 17h.01M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z'
        : tone === 'wait'
          ? 'M12 6v6l4 2M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0Z'
          : 'M12 16v-4M12 8h.01M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0Z';
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className={cn(
        'mt-0.5 h-4 w-4 shrink-0',
        tone === 'ok' && 'text-emerald-600 dark:text-emerald-400',
        tone === 'warn' && 'text-amber-600 dark:text-amber-400',
        tone === 'wait' && 'text-muted-foreground',
        tone === 'info' && 'text-sky-600 dark:text-sky-400',
      )}
    >
      <path d={path} />
    </svg>
  );
}

function Notice({ children }: { children: ReactNode }) {
  return (
    <p role="alert" className="p-6 text-sm text-muted-foreground">
      {children}
    </p>
  );
}
