import { RequestError, useErrorMessage } from '@broccoli/web-sdk/api';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Label,
  QueryView,
  type RecordOption,
  RecordPicker,
  Switch,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { Fragment, useId, useState } from 'react';

import { useStudioApi } from '../console/api.ts';
import { LIMITS } from '../contract.gen.ts';
import type {
  Capture,
  CaptureMachine,
  CaptureTeam,
  FeedRate,
  SeatsApplied,
} from '../feed/types.ts';
import { Address } from './Address.tsx';
import {
  CAPTURE_MANIFEST_PATH,
  CAPTURE_UNINSTALL_COMMAND,
  captureInstallCommand,
} from './addresses.ts';
import {
  behind,
  bySeat,
  cpuLoad,
  expiresIn,
  machineNeedsAttention,
  type MachineState,
  offPlan,
  troubleFirst,
} from './machines.ts';
import { useRelayStatus } from './TeamFeeds.tsx';

/** How often the machine list is read: twice a beat. */
const CAPTURE_POLL_MS = 5_000;

const captureKey = (contestId: number) =>
  ['studio', String(contestId), 'capture'] as const;

/**
 * The contestant machines that capture their own team's screen and webcam:
 * the code they enrol with, the switch that stops them all, the seat plan
 * that gives each its team, and every machine as it last beat.
 */
export function TeamMachines({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const studio = useStudioApi(contestId);
  const captureQuery = useLiveQuery({
    queryKey: captureKey(contestId),
    queryFn: studio.capture,
    pace: CAPTURE_POLL_MS,
    live: {
      pollOnly:
        'machines report by beating, with no event: their state moves with time',
    },
  });
  return (
    <section
      className="flex flex-col gap-3"
      aria-labelledby="studio-machines"
      data-testid="machines"
    >
      <h2 id="studio-machines" className="sr-only">
        {t('studio.setup.machines.title')}
      </h2>
      <p className="text-xs text-muted-foreground">
        {t('studio.setup.machines.hint')}
      </p>
      <NoRelay contestId={contestId} />
      <QueryView query={captureQuery}>
        {(capture) => (
          <>
            <div className="grid items-start gap-3 md:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
              <EnrolCode contestId={contestId} capture={capture} />
              <div className="flex min-w-0 flex-col gap-3">
                <PauseAll contestId={contestId} capture={capture} />
                <WallCopies
                  contestId={contestId}
                  thumbs={capture.thumbs}
                  onDemand={capture.on_demand}
                  started={capture.started}
                />
                <ScreenActivity
                  contestId={contestId}
                  activity={capture.activity}
                  thumbs={capture.thumbs}
                  started={capture.started}
                />
                <OnDemandFeeds
                  contestId={contestId}
                  onDemand={capture.on_demand}
                  thumbs={capture.thumbs}
                  started={capture.started}
                />
                <InstallAgent />
              </div>
            </div>
            <Machines contestId={contestId} capture={capture} />
          </>
        )}
      </QueryView>
    </section>
  );
}

/** The capture agent's digest for each platform, as this server lists it. */
interface AgentManifest {
  version: string;
  platforms: Record<string, { sha256: string }>;
}

/**
 * Reads this server's capture agent manifest: null when the server hands
 * out no agent, as one run without the release's downloads.
 */
async function readAgentManifest(): Promise<AgentManifest | null> {
  const response = await fetch(CAPTURE_MANIFEST_PATH);
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(String(response.status));
  return (await response.json()) as AgentManifest;
}

/**
 * How to put the agent on a machine: one command, run once per machine,
 * the digests it checks the download against, and how to take it off.
 */
function InstallAgent() {
  const { t } = useTranslation();
  const origin = window.location.origin;
  const manifestQuery = useQuery({
    queryKey: ['studio', 'capture-agent-manifest'],
    queryFn: readAgentManifest,
    staleTime: Infinity,
  });
  const manifest = useQueryState(manifestQuery);
  return (
    <div
      className="flex flex-col gap-2 rounded-md border p-3"
      data-testid="install-agent"
    >
      <h3 className="text-sm font-semibold">
        {t('studio.setup.machines.install.title')}
      </h3>
      {manifest.status === 'data' && manifest.data === null ? (
        <p className="text-xs" role="note" data-testid="install-missing">
          {t('studio.setup.machines.install.missing', { origin })}
        </p>
      ) : (
        <>
          <Address
            label={t('studio.setup.machines.install.command')}
            value={captureInstallCommand(origin)}
          />
          <p className="text-xs text-muted-foreground">
            {t('studio.setup.machines.install.hint')}
          </p>
        </>
      )}
      {manifest.status === 'data' && manifest.data ? (
        <div className="flex flex-col gap-1" data-testid="install-digests">
          <p className="text-xs font-semibold">
            {t('studio.setup.machines.install.digests')}
          </p>
          <dl className="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-xs">
            {Object.entries(manifest.data.platforms).map(
              ([platform, { sha256 }]) => (
                <Fragment key={platform}>
                  <dt className="font-mono text-muted-foreground">
                    {platform}
                  </dt>
                  <dd className="break-all font-mono">{sha256}</dd>
                </Fragment>
              ),
            )}
          </dl>
          <p className="text-xs text-muted-foreground">
            {t('studio.setup.machines.install.digestsHint')}
          </p>
        </div>
      ) : manifest.status === 'error' ? (
        <p className="text-xs text-muted-foreground">
          {t('studio.setup.machines.install.failed')}
        </p>
      ) : null}
      <Address
        label={t('studio.setup.machines.install.uninstall')}
        value={CAPTURE_UNINSTALL_COMMAND}
      />
    </div>
  );
}

/** Writes a capture answer into the page's read of it. */
function useSetCapture(contestId: number) {
  const queryClient = useQueryClient();
  return (capture: Capture) =>
    queryClient.setQueryData(captureKey(contestId), capture);
}

/** Machines wait for a relay to publish to; say so while none is set. */
function NoRelay({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const studio = useStudioApi(contestId);
  const feedsQuery = useQuery({
    queryKey: ['studio', String(contestId), 'feeds'],
    queryFn: studio.feeds,
  });
  const feeds = useQueryState(feedsQuery);
  if (feeds.status !== 'data' || feeds.data.relay_url) return null;
  return (
    <p
      className="rounded-md border border-amber-500/50 bg-amber-500/10 px-3 py-2 text-xs"
      role="note"
      data-testid="machines-no-relay"
    >
      {t('studio.setup.machines.noRelay')}
    </p>
  );
}

function EnrolCode({
  contestId,
  capture,
}: {
  contestId: number;
  capture: Capture;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setCapture = useSetCapture(contestId);
  const [confirm, confirmDialog] = useConfirmDialog();
  const onError = (error: unknown) =>
    toast.error(errorMessage(error, t('studio.setup.machines.failed')));
  const make = useMutation({
    mutationFn: studio.makeCaptureCode,
    onSuccess: setCapture,
    onError,
  });
  const live = capture.code !== null && capture.code_expires_in_secs !== null;
  const left = live ? expiresIn(capture.code_expires_in_secs ?? 0) : null;
  const revoke = () =>
    confirm({
      title: t('studio.setup.machines.code.revokeTitle'),
      description: t('studio.setup.machines.code.revokeHint'),
      confirmLabel: t('studio.setup.machines.code.revoke'),
      destructive: true,
      onConfirm: async () => setCapture(await studio.revokeCaptureCode()),
    });
  return (
    <div
      className="flex flex-col gap-2 rounded-md border p-3"
      data-testid="enrol-code"
    >
      <h3 className="text-sm font-semibold">
        {t('studio.setup.machines.code.title')}
      </h3>
      {capture.guessing ? (
        <p
          className="rounded-md border border-amber-500/50 bg-amber-500/10 px-2 py-1 text-xs"
          role="note"
          data-testid="code-guessing"
        >
          {t('studio.setup.machines.code.guessing')}
        </p>
      ) : null}
      {live && capture.code ? (
        <>
          <Address
            label={t('studio.setup.machines.code.label')}
            value={capture.code}
          />
          <p className="text-xs text-muted-foreground">
            {left ? t('studio.setup.machines.code.expires', left) : null}
          </p>
          {capture.started ? (
            <p
              className="rounded-md border border-amber-500/50 bg-amber-500/10 px-2 py-1 text-xs"
              role="note"
              data-testid="code-live-warning"
            >
              {t('studio.setup.machines.code.liveWhileRunning')}
            </p>
          ) : null}
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={make.isPending}
              onClick={() => make.mutate()}
            >
              {t('studio.setup.machines.code.replace')}
            </Button>
            <Button type="button" variant="ghost" size="sm" onClick={revoke}>
              {t('studio.setup.machines.code.revoke')}
            </Button>
          </div>
        </>
      ) : (
        <>
          <p className="text-xs text-muted-foreground">
            {t('studio.setup.machines.code.none')}
          </p>
          <Button
            type="button"
            className="self-start"
            disabled={make.isPending}
            onClick={() => make.mutate()}
          >
            {t('studio.setup.machines.code.make')}
          </Button>
        </>
      )}
      {confirmDialog}
    </div>
  );
}

/**
 * The switch that stops every machine, and whether they go on once the
 * contest is over, as for its closing ceremony: they stop by themselves
 * otherwise.
 */
function PauseAll({
  contestId,
  capture,
}: {
  contestId: number;
  capture: Capture;
}) {
  const { paused, over, after_end: afterEnd } = capture;
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setCapture = useSetCapture(contestId);
  const id = useId();
  const afterId = useId();
  const onError = (error: unknown) =>
    toast.error(errorMessage(error, t('studio.setup.machines.failed')));
  const pause = useMutation({
    mutationFn: studio.setCapturePaused,
    onSuccess: setCapture,
    onError,
  });
  const after = useMutation({
    mutationFn: studio.setCaptureAfterEnd,
    onSuccess: setCapture,
    onError,
  });
  return (
    <div className="flex flex-col gap-2 rounded-md border p-3">
      <div className="flex items-center gap-2">
        <Switch
          id={id}
          checked={!paused}
          disabled={pause.isPending}
          onCheckedChange={(on) => pause.mutate(!on)}
          data-testid="capture-on"
        />
        <Label htmlFor={id} className="text-sm font-semibold">
          {t('studio.setup.machines.on')}
        </Label>
      </div>
      <p
        className={
          paused
            ? 'text-xs text-amber-700 dark:text-amber-400'
            : 'text-xs text-muted-foreground'
        }
        role="status"
      >
        {paused
          ? t('studio.setup.machines.paused')
          : t('studio.setup.machines.running')}
      </p>
      <div className="flex items-center gap-2">
        <Switch
          id={afterId}
          checked={afterEnd}
          disabled={after.isPending}
          onCheckedChange={(on) => after.mutate(on)}
          data-testid="capture-after-end"
        />
        <Label htmlFor={afterId} className="text-sm">
          {t('studio.setup.machines.afterEnd')}
        </Label>
      </div>
      <p
        className={
          over
            ? 'text-xs text-amber-700 dark:text-amber-400'
            : 'text-xs text-muted-foreground'
        }
        role="status"
        data-testid="capture-after-end-state"
      >
        {over
          ? t('studio.setup.machines.over')
          : afterEnd
            ? t('studio.setup.machines.afterEndOn')
            : t('studio.setup.machines.afterEndOff', {
                minutes: LIMITS.CAPTURE_AFTER_END_MINUTES,
              })}
      </p>
    </div>
  );
}

/**
 * Asks before a switch that restarts every machine's capture, so each feed
 * drops for a moment, the one on air included: once the contest has
 * started or a team feed is being watched. Answers the asking function,
 * which runs `change(on)` once confirmed, and the dialog to render.
 */
function useRestartConfirm(contestId: number, started: boolean) {
  const { t } = useTranslation();
  const [confirm, confirmDialog] = useConfirmDialog();
  const relayState = useQueryState(useRelayStatus(contestId));
  const watched =
    relayState.status === 'data' &&
    relayState.data.teams.some(
      (team) => team.cam.readers > 0 || team.screen.readers > 0,
    );
  const ask = (on: boolean, change: (on: boolean) => void) =>
    started || watched
      ? confirm({
          title: t('studio.setup.machines.thumbsConfirmTitle'),
          description: t('studio.setup.machines.thumbsConfirmBody'),
          confirmLabel: on
            ? t('studio.setup.machines.thumbsConfirmOn')
            : t('studio.setup.machines.thumbsConfirmOff'),
          onConfirm: () => change(on),
        })
      : change(on);
  return [ask, confirmDialog] as const;
}

/**
 * The small copies' switch: whether machines send the small copies the
 * console's feed wall plays. A change restarts every machine's capture.
 */
function WallCopies({
  contestId,
  thumbs,
  onDemand,
  started,
}: {
  contestId: number;
  thumbs: boolean;
  /** On-demand feeds are on: the small copies stand in while a feed
      warms, so they stay on until it is off. */
  onDemand: boolean;
  /** The contest has started. */
  started: boolean;
}) {
  const { t } = useTranslation();
  const [ask, confirmDialog] = useRestartConfirm(contestId, started);
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setCapture = useSetCapture(contestId);
  const id = useId();
  const change = useMutation({
    mutationFn: studio.setCaptureThumbs,
    onSuccess: setCapture,
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.machines.failed'))),
  });
  return (
    <div className="flex flex-col gap-2 rounded-md border p-3">
      <div className="flex items-center gap-2">
        <Switch
          id={id}
          checked={thumbs}
          disabled={(thumbs && onDemand) || change.isPending}
          onCheckedChange={(on) => ask(on, change.mutate)}
          data-testid="capture-thumbs"
        />
        <Label htmlFor={id} className="text-sm font-semibold">
          {t('studio.setup.machines.thumbs')}
        </Label>
      </div>
      <p className="text-xs text-muted-foreground">
        {thumbs && onDemand
          ? t('studio.setup.machines.thumbsHeldOnDemand')
          : thumbs
            ? t('studio.setup.machines.thumbsOn')
            : t('studio.setup.machines.thumbsOff')}{' '}
        {t('studio.setup.machines.thumbsRestart')}
      </p>
      {confirmDialog}
    </div>
  );
}

/**
 * The screen activity switch: whether machines count how much each screen
 * changes, read off the small copies. With the small copies off it cannot
 * count, so it is off and says why. A change restarts every machine's
 * capture, as the small copies' switch does.
 */
function ScreenActivity({
  contestId,
  activity,
  thumbs,
  started,
}: {
  contestId: number;
  activity: boolean;
  thumbs: boolean;
  /** The contest has started. */
  started: boolean;
}) {
  const { t } = useTranslation();
  const [ask, confirmDialog] = useRestartConfirm(contestId, started);
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setCapture = useSetCapture(contestId);
  const id = useId();
  const change = useMutation({
    mutationFn: studio.setCaptureActivity,
    onSuccess: setCapture,
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.machines.failed'))),
  });
  return (
    <div className="flex flex-col gap-2 rounded-md border p-3">
      <div className="flex items-center gap-2">
        <Switch
          id={id}
          checked={activity && thumbs}
          disabled={!thumbs || change.isPending}
          onCheckedChange={(on) => ask(on, change.mutate)}
          data-testid="capture-activity"
        />
        <Label htmlFor={id} className="text-sm font-semibold">
          {t('studio.setup.machines.activity')}
        </Label>
      </div>
      <p className="text-xs text-muted-foreground">
        {thumbs
          ? t('studio.setup.machines.activityHint')
          : t('studio.setup.machines.activityNeedsCopies')}
      </p>
      {confirmDialog}
    </div>
  );
}

/**
 * The on-demand switch: whether machines send a feed at full rate only
 * while it is recorded or may be shown soon, the small copy standing in
 * while it warms. It needs the small copies. A change restarts every
 * machine's capture and every feed path on the relay, so every feed blinks
 * once: once the contest has started or a feed is watched, it asks first.
 */
function OnDemandFeeds({
  contestId,
  onDemand,
  thumbs,
  started,
}: {
  contestId: number;
  onDemand: boolean;
  thumbs: boolean;
  /** The contest has started. */
  started: boolean;
}) {
  const { t } = useTranslation();
  const [confirm, confirmDialog] = useConfirmDialog();
  const relayState = useQueryState(useRelayStatus(contestId));
  const watched =
    relayState.status === 'data' &&
    relayState.data.teams.some(
      (team) => team.cam.readers > 0 || team.screen.readers > 0,
    );
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setCapture = useSetCapture(contestId);
  const id = useId();
  const askFirst = (on: boolean) =>
    confirm({
      title: t('studio.setup.machines.onDemandConfirmTitle'),
      description: t('studio.setup.machines.onDemandConfirmBody'),
      confirmLabel: on
        ? t('studio.setup.machines.thumbsConfirmOn')
        : t('studio.setup.machines.thumbsConfirmOff'),
      onConfirm: () => change.mutate({ on, confirmed: true }),
    });
  const change = useMutation({
    mutationFn: studio.setCaptureOnDemand,
    onSuccess: setCapture,
    onError: (error, { on, confirmed }) => {
      // The contest started since this page last read it: the server asks
      // for the same confirm the page would have.
      if (
        !confirmed &&
        error instanceof RequestError &&
        error.status === 409 &&
        error.code.endsWith('ON_DEMAND_BLINKS')
      ) {
        askFirst(on);
        return;
      }
      toast.error(errorMessage(error, t('studio.setup.machines.failed')));
    },
  });
  const ask = (on: boolean) =>
    started || watched ? askFirst(on) : change.mutate({ on, confirmed: false });
  return (
    <div className="flex flex-col gap-2 rounded-md border p-3">
      <div className="flex items-center gap-2">
        <Switch
          id={id}
          checked={onDemand}
          disabled={(!thumbs && !onDemand) || change.isPending}
          onCheckedChange={ask}
          data-testid="capture-on-demand"
        />
        <Label htmlFor={id} className="text-sm font-semibold">
          {t('studio.setup.machines.onDemand')}
        </Label>
      </div>
      <p className="text-xs text-muted-foreground">
        {!thumbs
          ? t('studio.setup.machines.onDemandNeedsCopies')
          : onDemand
            ? t('studio.setup.machines.onDemandOn')
            : t('studio.setup.machines.onDemandOff')}{' '}
        {t('studio.setup.machines.onDemandBlink')}
      </p>
      {confirmDialog}
    </div>
  );
}

/**
 * Confirms every machine that enrolled again in one press, as after the lab
 * was reinstalled. One alone is confirmed on its row, and so is one whose
 * enrolment another machine uses: that one needs a look first.
 */
function ConfirmAll({
  contestId,
  machines,
}: {
  contestId: number;
  /** The machines waiting to be confirmed. */
  machines: CaptureMachine[];
}) {
  const { t } = useTranslation();
  const [confirm, confirmDialog] = useConfirmDialog();
  const studio = useStudioApi(contestId);
  const setCapture = useSetCapture(contestId);
  const n = machines.length;
  // What the dialog says is what is confirmed: one that enrols while it is
  // open waits for the next press.
  const ask = () =>
    confirm({
      title: t('studio.setup.machines.confirmAll.title', { n }),
      description: t('studio.setup.machines.confirmAll.hint'),
      confirmLabel: t('studio.setup.machines.confirmAll.confirm'),
      onConfirm: async () =>
        setCapture(await studio.confirmMachines(machines.map(({ id }) => id))),
    });
  return (
    <>
      {n > 1 ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="self-start"
          onClick={ask}
        >
          {t('studio.setup.machines.confirmAll.open', { n })}
        </Button>
      ) : null}
      {confirmDialog}
    </>
  );
}

/**
 * Gives each enrolled machine the team the contest's seat plan names for
 * it. Machines enrolled after this pick their team up on their own.
 */
function AssignFromSeatPlan({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setCapture = useSetCapture(contestId);
  const [applied, setApplied] = useState<SeatsApplied | null>(null);
  const assigning = useMutation({
    mutationFn: studio.assignFromSeatPlan,
    onSuccess: ({ applied, capture }) => {
      setCapture(capture);
      setApplied(applied);
    },
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.machines.seats.failed'))),
  });
  return (
    <>
      <Button
        type="button"
        variant="outline"
        size="sm"
        className="self-start"
        disabled={assigning.isPending}
        onClick={() => assigning.mutate()}
      >
        {t('studio.setup.machines.seats.open')}
      </Button>
      <Dialog
        open={applied !== null}
        onOpenChange={(next) => {
          if (!next) setApplied(null);
        }}
      >
        <DialogContent className="max-w-2xl">
          <DialogHeader>
            <DialogTitle>{t('studio.setup.machines.seats.title')}</DialogTitle>
            <DialogDescription>
              {t('studio.setup.machines.seats.hint')}
            </DialogDescription>
          </DialogHeader>
          {applied ? <SeatsResult applied={applied} /> : null}
          <DialogFooter>
            <Button type="button" onClick={() => setApplied(null)}>
              {t('studio.setup.machines.seats.done')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}

function SeatsResult({ applied }: { applied: SeatsApplied }) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-3 text-sm" data-testid="seats-result">
      <p role="status">
        {t('studio.setup.machines.seats.assigned', { n: applied.assigned })}
      </p>
      {applied.unknown_hosts.length > 0 ? (
        <Unknown
          title={t('studio.setup.machines.seats.unknownHosts', {
            n: applied.unknown_hosts.length,
          })}
          names={applied.unknown_hosts}
        />
      ) : null}
    </div>
  );
}

/** Seat plan machines that have not enrolled yet. */
function Unknown({ title, names }: { title: string; names: string[] }) {
  const format = useFormat();
  return (
    <div className="flex flex-col gap-1">
      <p className="text-amber-700 dark:text-amber-400">{title}</p>
      <p className="max-h-24 overflow-y-auto break-all rounded-md border px-2 py-1 font-mono text-xs text-muted-foreground">
        {format.list(names)}
      </p>
    </div>
  );
}

const STATE_CLASS: Record<MachineState, string> = {
  over: 'text-muted-foreground',
  silent: 'font-semibold text-red-700 dark:text-red-400',
  failing: 'font-semibold text-red-700 dark:text-red-400',
  unassigned: 'text-amber-700 dark:text-amber-400',
  screenOnly: 'text-amber-700 dark:text-amber-400',
  camOnly: 'text-amber-700 dark:text-amber-400',
  behind: 'text-amber-700 dark:text-amber-400',
  stopped: 'text-muted-foreground',
  unconfirmed: 'font-semibold text-amber-700 dark:text-amber-400',
  paused: 'text-muted-foreground',
  capturing: 'text-emerald-700 dark:text-emerald-400',
};

function Machines({
  contestId,
  capture,
}: {
  contestId: number;
  capture: Capture;
}) {
  const { t } = useTranslation();
  const switchId = useId();
  const [onlyAttention, setOnlyAttention] = useState(false);
  const sorted = troubleFirst(capture.agents, capture);
  const capturing = sorted.filter(({ state }) => state === 'capturing').length;
  const attention = sorted.filter(({ machine, state }) =>
    machineNeedsAttention(machine, state),
  ).length;
  const shown = onlyAttention
    ? sorted.filter(({ machine, state }) =>
        machineNeedsAttention(machine, state),
      )
    : sorted;
  const teams = bySeat(capture.teams);
  // Which machine holds each team, so the picker says a pick moves it.
  const holder = new Map<number, string>();
  for (const machine of capture.agents) {
    if (machine.user_id !== null) holder.set(machine.user_id, machine.hostname);
  }
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-sm" role="status" data-testid="machines-summary">
          {capture.agents.length === 0
            ? t('studio.setup.machines.empty')
            : [
                t('studio.setup.machines.count', { n: capture.agents.length }),
                t('studio.setup.machines.capturing', { n: capturing }),
                ...(attention > 0
                  ? [t('studio.setup.machines.attention', { n: attention })]
                  : []),
              ].join(' · ')}
        </p>
        <div className="flex flex-wrap items-center gap-3">
          {capture.agents.length > 0 ? (
            <div className="flex items-center gap-2">
              <Switch
                id={switchId}
                checked={onlyAttention}
                onCheckedChange={setOnlyAttention}
              />
              <Label htmlFor={switchId} className="text-sm">
                {t('studio.setup.machines.onlyAttention')}
              </Label>
            </div>
          ) : null}
          <ConfirmAll
            contestId={contestId}
            machines={capture.agents.filter(
              (agent) => agent.reenrolled && !agent.identity_changed,
            )}
          />
          <AssignFromSeatPlan contestId={contestId} />
        </div>
      </div>
      {capture.agents.length > 0 ? (
        <div className="max-h-[32rem] overflow-auto rounded-md border">
          <table
            className="w-full min-w-[36rem] table-fixed text-sm"
            data-testid="machines-table"
          >
            <colgroup>
              <col className="w-32" />
              <col className="w-60" />
              <col />
              <col className="w-32" />
            </colgroup>
            <thead className="sticky top-0 z-10 bg-background text-left text-xs text-muted-foreground">
              <tr className="border-b">
                <th className="px-3 py-2 font-normal">
                  {t('studio.setup.machines.machine')}
                </th>
                <th className="px-3 py-2 font-normal">
                  {t('studio.setup.machines.team')}
                </th>
                <th className="px-3 py-2 font-normal">
                  {t('studio.setup.machines.state')}
                </th>
                <th className="px-3 py-2 font-normal">
                  <span className="sr-only">
                    {t('studio.setup.machines.actions')}
                  </span>
                </th>
              </tr>
            </thead>
            <tbody className="divide-y">
              {shown.map(({ machine, state }) => (
                <MachineRow
                  key={machine.id}
                  contestId={contestId}
                  machine={machine}
                  state={state}
                  teams={teams}
                  holder={holder}
                />
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
    </div>
  );
}

function MachineRow({
  contestId,
  machine,
  state,
  teams,
  holder,
}: {
  contestId: number;
  machine: CaptureMachine;
  state: MachineState;
  teams: CaptureTeam[];
  holder: Map<number, string>;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setCapture = useSetCapture(contestId);
  const [confirm, confirmDialog] = useConfirmDialog();
  const [open, setOpen] = useState(false);
  const onError = (error: unknown) =>
    toast.error(errorMessage(error, t('studio.setup.machines.failed')));
  const assign = useMutation({
    mutationFn: (assignment: { user_id: number | null; stopped: boolean }) =>
      studio.assignMachine(machine.id, assignment),
    onSuccess: setCapture,
    onError,
  });
  const confirmed = useMutation({
    mutationFn: () => studio.confirmMachine(machine.id),
    onSuccess: setCapture,
    onError,
  });
  const teamOption = (team: CaptureTeam): RecordOption => {
    const on = holder.get(team.user_id);
    const seat = [team.room, team.seat].filter(Boolean).join(' ');
    return {
      value: team.user_id,
      label: team.display_name,
      detail:
        on && on !== machine.hostname
          ? t('studio.setup.machines.onMachine', { hostname: on })
          : seat || team.username,
    };
  };
  const selected: RecordOption | null =
    machine.user_id === null
      ? null
      : {
          value: machine.user_id,
          label: machine.display_name ?? machine.username ?? '',
        };
  const forget = () =>
    confirm({
      title: t('studio.setup.machines.forgetTitle', {
        hostname: machine.hostname,
      }),
      description: t('studio.setup.machines.forgetHint'),
      confirmLabel: t('studio.setup.machines.forget'),
      destructive: true,
      onConfirm: async () => setCapture(await studio.forgetMachine(machine.id)),
    });
  return (
    <Fragment>
      <tr
        data-testid="machine"
        data-state={state}
        data-reenrolled={machine.reenrolled || undefined}
        data-off-plan={offPlan(machine) || undefined}
      >
        <td className="px-1.5 py-1.5 align-top">
          <div className="flex min-w-0 items-start gap-1">
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-6 shrink-0"
              aria-expanded={open}
              aria-label={t('studio.setup.machines.details', {
                hostname: machine.hostname,
              })}
              onClick={() => setOpen(!open)}
            >
              {open ? <ChevronDown /> : <ChevronRight />}
            </Button>
            <span className="min-w-0 break-all pt-0.5 font-mono text-xs">
              {machine.hostname}
            </span>
          </div>
        </td>
        <td className="px-3 py-1.5">
          <RecordPicker
            label={t('studio.setup.machines.teamOf', {
              hostname: machine.hostname,
            })}
            placeholder={t('studio.setup.machines.noTeam')}
            searchPlaceholder={t('studio.setup.machines.findTeam')}
            queryKey={[
              'studio',
              String(contestId),
              'capture-teams',
              machine.id,
            ]}
            load={async (search) => {
              const needle = search.toLowerCase();
              return teams
                .filter((team) =>
                  [team.display_name, team.username, team.room, team.seat]
                    .filter(Boolean)
                    .some((text) => text?.toLowerCase().includes(needle)),
                )
                .map(teamOption);
            }}
            selected={selected}
            onChange={(option) =>
              assign.mutate({
                user_id: option === null ? null : Number(option.value),
                stopped: machine.stopped,
              })
            }
          />
        </td>
        <td className="px-3 py-1.5">
          <div className="flex min-w-0 flex-col">
            <span className={STATE_CLASS[state]}>
              {t(`studio.setup.machines.states.${state}`)}
            </span>
            <Detail machine={machine} state={state} />
            {machine.plan_team !== null ? (
              <span className="break-words text-xs text-amber-700 dark:text-amber-400">
                {t('studio.setup.machines.planTeam', {
                  team: machine.plan_team,
                })}
              </span>
            ) : null}
            {machine.plan_machine !== null ? (
              <span className="break-words text-xs text-amber-700 dark:text-amber-400">
                {t('studio.setup.machines.planMachine', {
                  hostname: machine.plan_machine,
                })}
              </span>
            ) : null}
            {machine.reenrolled ? (
              <span className="flex flex-wrap items-center gap-x-2 text-xs">
                <span className="text-amber-700 dark:text-amber-400">
                  {machine.identity_changed
                    ? t('studio.setup.machines.identityChanged', {
                        hostname: machine.report?.hostname || '?',
                      })
                    : t('studio.setup.machines.reenrolled')}
                </span>
                <Button
                  type="button"
                  variant="link"
                  size="sm"
                  className="h-auto p-0 text-xs"
                  disabled={confirmed.isPending}
                  onClick={() => confirmed.mutate()}
                >
                  {t('studio.setup.machines.confirm')}
                </Button>
              </span>
            ) : null}
          </div>
        </td>
        <td className="whitespace-nowrap px-3 py-1.5 text-right">
          {machine.user_id !== null ? (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={assign.isPending}
              onClick={() =>
                assign.mutate({
                  user_id: machine.user_id,
                  stopped: !machine.stopped,
                })
              }
            >
              {machine.stopped
                ? t('studio.setup.machines.start')
                : t('studio.setup.machines.stop')}
            </Button>
          ) : null}
          <Button type="button" variant="ghost" size="sm" onClick={forget}>
            {t('studio.setup.machines.forget')}
          </Button>
          {confirmDialog}
        </td>
      </tr>
      {open ? (
        <tr data-testid="machine-details" className="bg-muted/40">
          <td colSpan={4} className="px-3 py-2">
            <Facts machine={machine} />
          </td>
        </tr>
      ) : null}
    </Fragment>
  );
}

/** One feed's measured rate against its own, as staff read it. */
function rateText(
  t: ReturnType<typeof useTranslation>['t'],
  { feed, fps, want }: FeedRate,
): string {
  return t(
    feed === 'cam'
      ? 'studio.setup.machines.rate.cam'
      : 'studio.setup.machines.rate.screen',
    { fps: Math.round(fps), want },
  );
}

/** Everything a machine last reported, uncut. */
function Facts({ machine }: { machine: CaptureMachine }) {
  const { t } = useTranslation();
  const format = useFormat();
  const report = machine.report;
  const seen = machine.seen_secs_ago;
  const rows: [string, string][] = [
    [
      t('studio.setup.machines.facts.seen'),
      seen === null
        ? t('studio.setup.machines.neverBeat')
        : t('studio.setup.machines.facts.secsAgo', { secs: Math.round(seen) }),
    ],
    [
      t('studio.setup.machines.facts.cameras'),
      report && report.cameras.length > 0
        ? format.list(report.cameras)
        : t('studio.setup.machines.noCamera'),
    ],
    [
      t('studio.setup.machines.facts.screen'),
      report?.screen
        ? t('studio.setup.machines.facts.screenFound')
        : t('studio.setup.machines.facts.screenMissing'),
    ],
    [t('studio.setup.machines.facts.restarts'), String(report?.restarts ?? 0)],
    [
      t('studio.setup.machines.facts.rates'),
      report && report.rates.length > 0
        ? format.list(report.rates.map((rate) => rateText(t, rate)))
        : t('studio.setup.machines.facts.noRate'),
    ],
    [
      t('studio.setup.machines.facts.cpu'),
      report?.cpu_busy == null
        ? t('studio.setup.machines.facts.cpuUnknown')
        : t('studio.setup.machines.facts.cpuBusy', {
            pct: Math.round(report.cpu_busy * 100),
          }),
    ],
    [t('studio.setup.machines.facts.version'), report?.version ?? ''],
    [
      t('studio.setup.machines.facts.error'),
      report?.last_error ?? t('studio.setup.machines.facts.noError'),
    ],
  ];
  return (
    <dl className="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-4 gap-y-1 text-xs">
      {rows.map(([label, value]) => (
        <Fragment key={label}>
          <dt className="text-muted-foreground">{label}</dt>
          <dd className="whitespace-pre-wrap break-words">{value}</dd>
        </Fragment>
      ))}
    </dl>
  );
}

/** Why a machine stands as it does: its silence, its webcam, its error. */
function Detail({
  machine,
  state,
}: {
  machine: CaptureMachine;
  state: MachineState;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const report = machine.report;
  const seen = machine.seen_secs_ago;
  const error =
    report?.last_error && state !== 'capturing' && state !== 'behind'
      ? report.last_error
      : null;
  const slow = state === 'behind' && report ? behind(report.rates) : [];
  return (
    <>
      {state === 'silent' ? (
        <span className="text-xs text-muted-foreground">
          {seen === null
            ? t('studio.setup.machines.neverBeat')
            : t('studio.setup.machines.silentFor', { secs: Math.round(seen) })}
        </span>
      ) : report ? (
        <span
          className="truncate text-xs text-muted-foreground"
          title={format.list(report.cameras)}
        >
          {report.cameras.length === 0
            ? t('studio.setup.machines.noCamera')
            : report.cameras[0]}
          {report.restarts > 0
            ? ` · ${t('studio.setup.machines.restarts', { n: report.restarts })}`
            : ''}
        </span>
      ) : null}
      {slow.length > 0 && report ? (
        <span
          className="truncate text-xs text-amber-700 dark:text-amber-400"
          data-testid="machine-behind"
        >
          {format.list(slow.map((rate) => rateText(t, rate)))}
          {report.cpu_busy === null
            ? ''
            : ` · ${t(
                cpuLoad(report.cpu_busy) === 'busy'
                  ? 'studio.setup.machines.cpuBusy'
                  : 'studio.setup.machines.cpuIdle',
                { pct: Math.round(report.cpu_busy * 100) },
              )}`}
        </span>
      ) : null}
      {error ? (
        <span
          className="truncate text-xs text-red-700 dark:text-red-400"
          title={error}
        >
          {error}
        </span>
      ) : null}
    </>
  );
}
