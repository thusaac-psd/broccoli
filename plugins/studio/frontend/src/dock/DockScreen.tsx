import { useServerNow } from '@broccoli/web-sdk/api';
import { formatList, useTranslation } from '@broccoli/web-sdk/i18n';
import { FRAME_RATE } from '@broccoli/web-sdk/motion';
import { screenKey, screenParams } from '@broccoli/web-sdk/screen';
import {
  Button,
  Input,
  Label,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { useLocation } from 'react-router';

import { CONSOLE_SCENES } from '../console/Composer.tsx';
import { dataAgeMs, useScreenFeed } from '../feed/use-screen-feed.ts';
import { useHeartbeat } from '../heartbeat.ts';
import type { Issue } from '../issue-reports.ts';
import { CANVAS } from '../setup/obs.ts';
import { cutOf, type Scene, SCENES } from '../shot.ts';
import { useIssueReports } from '../use-issue-reports.ts';
import { fpsShown, FULL_FPS, underFull } from './frame-rate.ts';
import type { ObsLink } from './obs-socket.ts';
import {
  COLLECTION_NAMES,
  cutTo,
  defaultMap,
  type SceneMap,
  usableMap,
} from './scene-map.ts';
import { DROPPING, streamShowing } from './stream-health.ts';
import { useObs } from './use-obs.ts';
import { useReloads } from './use-reloads.ts';

/** Every scene that goes on air, in the console's order: a replay is offered
    apart from its scenes. */
const AIRED_SCENES: readonly Scene[] = [...CONSOLE_SCENES, 'replay'];

/** What leaves a scene to the director in OBS. */
const LEAVE = '__leave__';

const stored = (name: string) => {
  try {
    return window.localStorage.getItem(name);
  } catch {
    return null;
  }
};
const store = (name: string, value: string) => {
  try {
    window.localStorage.setItem(name, value);
  } catch {
    // A browser that keeps nothing asks again next time.
  }
};

const LINK_DOT: Record<ObsLink, string> = {
  connected: 'bg-emerald-500',
  connecting: 'bg-amber-400',
  'wrong-password': 'bg-destructive',
  unreachable: 'bg-destructive',
};

/**
 * The dock in OBS (Docks → Custom Browser Docks): it follows what the
 * director takes and switches OBS to the scene that goes with it, says how
 * the stream stands, and reloads an overlay that went silent. Opened with
 * the contest's broadcast key in the address's fragment, like the overlays.
 */
export function DockScreen() {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const contestId = Number(/\/contests\/(\d+)\//.exec(pathname)?.[1]);
  const params = useMemo(() => screenParams(), []);
  const key = screenKey(params);
  const source = params.get('source')?.trim() || 'dock';
  const feed = useScreenFeed(contestId, key, { withPictures: false });
  const now = useServerNow(1000);

  const passwordName = 'broccoli.studio.dock.obs-password';
  const [password, setPassword] = useState(() => stored(passwordName) ?? '');
  const [typed, setTyped] = useState('');
  const [attempt, setAttempt] = useState(0);
  const obs = useObs(key ? password : null, attempt);
  const reloads = useReloads(contestId, key, obs.socket, source);

  const followName = `broccoli.studio.dock.${contestId}.follow`;
  const [follow, setFollow] = useState(() => stored(followName) !== 'off');
  const mapName = `broccoli.studio.dock.${contestId}.scenes`;
  const [saved, setSaved] = useState<Record<string, string | null> | null>(
    () => {
      try {
        return JSON.parse(stored(mapName) ?? 'null') as Record<
          string,
          string | null
        > | null;
      } catch {
        return null;
      }
    },
  );
  const map: SceneMap = useMemo(
    () =>
      usableMap(saved, obs.scenes, defaultMap(obs.scenes, COLLECTION_NAMES)),
    [saved, obs.scenes],
  );
  const choose = (scene: Scene, obsScene: string | null) => {
    const next = { ...map, [scene]: obsScene };
    setSaved(next);
    store(mapName, JSON.stringify(next));
  };

  // Each take cuts OBS once, when the program changes; what the director
  // does in OBS by hand stays until the next take.
  const show = feed.show.data;
  // The shot on air, not the show's version nor what changes within the shot:
  // none of those may undo a cut the director made in OBS.
  const taken = show ? JSON.stringify(cutOf(show.program)) : null;
  const lastTaken = useRef<string | null>(null);
  const [cutError, setCutError] = useState(false);
  useEffect(() => {
    if (!show || taken === null) return;
    const first = lastTaken.current === null;
    if (lastTaken.current === taken) return;
    lastTaken.current = taken;
    if (first || !follow || !obs.socket) return;
    const target = cutTo(show.program.scene, map, obs.program);
    if (!target) return;
    obs.socket.request('SetCurrentProgramScene', { sceneName: target }).then(
      () => setCutError(false),
      () => setCutError(true),
    );
  }, [taken, show, follow, obs.socket, obs.program, map]);
  const matchNow = () => {
    if (!show || !obs.socket) return;
    const target = cutTo(show.program.scene, map, obs.program);
    if (target)
      void obs.socket
        .request('SetCurrentProgramScene', { sceneName: target })
        .catch(() => setCutError(true));
  };

  // What the stream stands at, for Operations; a stream stopped counts only
  // once this dock has seen it live.
  const stream = obs.stream;
  const [seenLive, setSeenLive] = useState(false);
  useEffect(() => {
    if (stream?.state === 'live') setSeenLive(true);
  }, [stream?.state]);
  const standing: Issue[] = [];
  if (obs.link === 'wrong-password' || obs.link === 'unreachable') {
    standing.push({ condition: 'obs', summary: `OBS ${obs.link}` });
  }
  if (stream?.state === 'reconnecting') {
    standing.push({ condition: 'stream', summary: 'Stream reconnecting' });
  } else if (stream?.state === 'off' && seenLive) {
    standing.push({ condition: 'stream', summary: 'Stream stopped' });
  }
  // The collection is laid out on a 1920x1080 canvas: on another, every
  // scene comes out misplaced.
  const canvas = obs.link === 'connected' ? obs.canvas : null;
  const wrongCanvas =
    canvas !== null &&
    (canvas.width !== CANVAS.width || canvas.height !== CANVAS.height);
  if (wrongCanvas) {
    standing.push({
      condition: 'canvas',
      summary: `OBS canvas ${canvas.width}x${canvas.height}, not ${CANVAS.width}x${CANVAS.height}`,
    });
  }
  // The overlay's motion is planned for 60 frames a second: under it a
  // climbing board looks to stand still.
  const slow = obs.link === 'connected' ? obs.slow : [];
  const under = underFull(canvas?.fps ?? null, slow);
  // Operations reads issues in English, as the other OBS ones.
  const rateSummary =
    under.length > 0
      ? `Drawn under ${FRAME_RATE} fps: ${formatList(under, 'en')}`
      : null;
  const slowCanvas = canvas !== null && canvas.fps < FULL_FPS;
  if (rateSummary) {
    standing.push({ condition: 'frame-rate', summary: rateSummary });
  }
  if (stream && stream.dropped >= DROPPING) {
    standing.push({
      condition: 'frames',
      summary: `${(stream.dropped * 100).toFixed(1)}% of frames dropped in the last minute`,
    });
  }
  useHeartbeat({
    contestId,
    key,
    kind: 'dock',
    source,
    showing:
      obs.link === 'connected' ? streamShowing(stream) : `obs ${obs.link}`,
    showVersion: show?.version ?? null,
    dataAgeMs: () => dataAgeMs(feed, performance.now()),
    streaming:
      obs.link === 'connected' && stream ? stream.state === 'live' : null,
  });
  useIssueReports({ contestId, key, source, feed, standing });

  const passwordId = useId();
  if (!key) {
    return (
      <div className="dark flex min-h-screen items-center justify-center bg-background p-4 text-foreground">
        <p className="text-center text-sm text-muted-foreground">
          {t('studio.dock.noKey')}
        </p>
      </div>
    );
  }

  const onAir = show?.program.scene;
  // OBS shows another scene than the one mapped to what is on air: after a
  // cut by hand, or after OBS came back while takes went on without it.
  const apart =
    obs.link === 'connected' &&
    obs.program !== null &&
    onAir !== undefined &&
    cutTo(onAir, map, obs.program) !== null;
  const sceneLabel = (scene: string) =>
    (SCENES as readonly string[]).includes(scene)
      ? t(`studio.console.scenes.${scene as Scene}`)
      : scene;

  return (
    <div className="dark flex min-h-screen flex-col gap-3 bg-background p-3 text-sm text-foreground">
      <section
        className="flex flex-col gap-2"
        aria-label={t('studio.dock.obs')}
      >
        <div className="flex items-center gap-2" data-link={obs.link}>
          <span
            className={cn('size-2.5 shrink-0 rounded-full', LINK_DOT[obs.link])}
            aria-hidden
          />
          <span className="font-medium">
            {obs.link === 'wrong-password' && password === ''
              ? t('studio.dock.link.needsPassword')
              : t(`studio.dock.link.${obs.link}`)}
          </span>
        </div>
        {obs.link === 'wrong-password' && (
          <p className="text-xs text-muted-foreground">
            {t('studio.dock.passwordHint')}
          </p>
        )}
        {obs.link === 'unreachable' && (
          <p className="text-xs text-muted-foreground">
            {t('studio.dock.link.unreachableHint')}
          </p>
        )}
        {(obs.link === 'wrong-password' || obs.link === 'unreachable') && (
          <form
            className="flex flex-col gap-1.5"
            onSubmit={(event) => {
              event.preventDefault();
              // Left empty, it tries again with the password it has.
              if (typed) {
                setPassword(typed);
                store(passwordName, typed);
              }
              setAttempt((n) => n + 1);
            }}
          >
            <Label htmlFor={passwordId} className="text-xs">
              {t('studio.dock.password')}
            </Label>
            <div className="flex gap-1.5">
              <Input
                id={passwordId}
                type="password"
                autoComplete="off"
                value={typed}
                onChange={(event) => setTyped(event.target.value)}
              />
              <Button type="submit" variant="secondary">
                {t('studio.dock.connect')}
              </Button>
            </div>
          </form>
        )}
      </section>

      {obs.link === 'connected' && (
        <>
          {wrongCanvas && (
            <p
              className="rounded-md border border-amber-500/50 bg-amber-500/10 px-2 py-1.5 text-xs text-amber-300"
              role="alert"
              data-testid="dock-canvas"
            >
              {t('studio.dock.canvas', {
                width: canvas.width,
                height: canvas.height,
              })}
            </p>
          )}
          {rateSummary && (
            <div
              className="flex flex-col gap-1 rounded-md border border-amber-500/50 bg-amber-500/10 px-2 py-1.5 text-xs text-amber-300"
              role="alert"
              data-testid="dock-frame-rate"
            >
              {canvas && slowCanvas && (
                <p>
                  {t('studio.dock.canvasFps', { fps: fpsShown(canvas.fps) })}
                </p>
              )}
              {slow.map((source) => (
                <p key={source.inputName}>
                  {t('studio.dock.sourceFps', {
                    name: source.inputName,
                    fps: fpsShown(source.fps),
                  })}
                </p>
              ))}
            </div>
          )}
          <section
            className="flex flex-col gap-1 rounded-md border p-2"
            aria-label={t('studio.dock.stream')}
            data-stream={stream?.state ?? 'unknown'}
          >
            <div className="flex items-baseline justify-between gap-2">
              <span className="text-xs text-muted-foreground">
                {t('studio.dock.stream')}
              </span>
              <span
                className={cn(
                  'font-medium',
                  stream?.state === 'live' && 'text-emerald-400',
                  stream?.state === 'reconnecting' && 'text-amber-300',
                  stream?.state === 'off' && seenLive && 'text-destructive',
                )}
              >
                {t(`studio.dock.streamState.${stream?.state ?? 'off'}`)}
                {stream?.state === 'live' && stream.kbps !== null
                  ? ` · ${t('studio.dock.kbps', { kbps: stream.kbps })}`
                  : ''}
              </span>
            </div>
            {stream && stream.dropped >= DROPPING && (
              <p className="text-xs text-amber-300">
                {t('studio.dock.dropped', {
                  percent: (stream.dropped * 100).toFixed(1),
                })}
              </p>
            )}
          </section>

          <section
            className="flex flex-col gap-2"
            aria-label={t('studio.dock.follow')}
          >
            <div className="flex items-center justify-between gap-2">
              <Label htmlFor={`${passwordId}-follow`}>
                {t('studio.dock.follow')}
              </Label>
              <Switch
                id={`${passwordId}-follow`}
                checked={follow}
                onCheckedChange={(on) => {
                  setFollow(on);
                  store(followName, on ? 'on' : 'off');
                }}
              />
            </div>
            <p className="text-xs text-muted-foreground">
              {follow ? t('studio.dock.followOn') : t('studio.dock.followOff')}
            </p>
            <div className="flex items-center justify-between gap-2 rounded-md bg-muted/40 px-2 py-1.5">
              <span className="min-w-0 truncate">
                {t('studio.dock.onAir', {
                  scene: onAir ? sceneLabel(onAir) : '—',
                  obs: obs.program ?? '—',
                })}
              </span>
              <Button
                type="button"
                size="sm"
                variant={apart ? 'default' : 'outline'}
                disabled={!onAir || !cutTo(onAir, map, obs.program)}
                onClick={matchNow}
              >
                {t('studio.dock.matchNow')}
              </Button>
            </div>
            {apart && (
              <p className="text-xs text-amber-700 dark:text-amber-400">
                {t('studio.dock.apart')}
              </p>
            )}
            {cutError && (
              <p className="text-xs text-destructive" role="alert">
                {t('studio.dock.cutFailed')}
              </p>
            )}
          </section>

          <section
            className="flex flex-col gap-1.5"
            aria-label={t('studio.dock.scenes')}
          >
            <h2 className="text-xs font-medium text-muted-foreground">
              {t('studio.dock.scenes')}
            </h2>
            {AIRED_SCENES.map((scene) => (
              <div
                key={scene}
                className={cn(
                  'grid grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)] items-center gap-2',
                  scene === onAir && 'font-medium',
                )}
              >
                <span className="truncate" id={`${passwordId}-${scene}`}>
                  {sceneLabel(scene)}
                </span>
                <Select
                  value={map[scene] ?? LEAVE}
                  onValueChange={(value) =>
                    choose(scene, value === LEAVE ? null : value)
                  }
                >
                  <SelectTrigger
                    className="h-8"
                    aria-labelledby={`${passwordId}-${scene}`}
                    data-scene={scene}
                  >
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value={LEAVE}>
                      {t('studio.dock.leave')}
                    </SelectItem>
                    {obs.scenes.map((name) => (
                      <SelectItem key={name} value={name}>
                        {name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            ))}
          </section>

          {reloads.length > 0 && (
            <section
              className="flex flex-col gap-1"
              aria-label={t('studio.dock.reloads')}
            >
              <h2 className="text-xs font-medium text-muted-foreground">
                {t('studio.dock.reloads')}
              </h2>
              <ul className="flex flex-col gap-0.5 text-xs">
                {reloads.map((reload) => (
                  <li key={`${reload.source}-${reload.at}`}>
                    {t('studio.dock.reloaded', {
                      source: reload.inputName,
                      silent: reload.silentSecs,
                      ago: Math.max(0, Math.round((now - reload.at) / 1000)),
                    })}
                  </li>
                ))}
              </ul>
            </section>
          )}
        </>
      )}
    </div>
  );
}
