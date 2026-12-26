import { useErrorMessage, useServerNow } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import {
  Badge,
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  EmptyState,
  Input,
  Label,
  PageLayout,
  QueryView,
  Switch,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Timestamp,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect, useId, useMemo, useState } from 'react';
import { Link, useLocation } from 'react-router';

import {
  type BroadcastKey,
  type BroadcastScope,
  useBroadcastApi,
  useStudioApi,
} from '../console/api.ts';
import { useConsoleKey } from '../console/console-key.ts';
import { consoleKeyLabel, consoleKeyOwner } from '../console/key-label.ts';
import { bySeverity, type Source } from '../console/model.ts';
import { KeyFailed } from '../console/StudioConsole.tsx';
import { DanmakuSetup } from '../danmaku/DanmakuSetup.tsx';
import { useScreenFeed } from '../feed/use-screen-feed.ts';
import { RELEASE } from '../heartbeat.ts';
import { useRelayReach } from '../relay-reach.ts';
import { resolveShot } from '../shot.ts';
import { shotName } from '../ShotFrame.tsx';
import { StudioLinks } from '../StudioLinks.tsx';
import { useSuggestions } from '../suggestions/use-suggestions.ts';
import { Address } from './Address.tsx';
import {
  CHECK_SOURCES,
  consoleAddress,
  directorInstallCommand,
  directorUninstallCommand,
  DOCK_SOURCES,
  dockAddress,
  isLoopback,
  mcAddress,
  OVERLAY_SOURCES,
  overlayAddress,
  relayInstallCommand,
  relayUninstallCommand,
} from './addresses.ts';
import { DeskNotes } from './DeskNotes.tsx';
import { machineNeedsAttention, troubleFirst } from './machines.ts';
import { ObsExport } from './ObsExport.tsx';
import {
  type Check as PreflightCheck,
  overall,
  preflight,
  type Read as PreflightRead,
} from './preflight.ts';
import { Qr } from './Qr.tsx';
import { RecordingPanel } from './Recording.tsx';
import { TeamFeeds, useRelayStatus } from './TeamFeeds.tsx';
import { TeamMachines } from './TeamMachines.tsx';

const KEYS_POLL_MS = 10_000;
const SOURCES_POLL_MS = 3_000;
/** The capture machines' code changes rarely: read now and then. */
const CAPTURE_POLL_MS = 10_000;

/** The page's tabs, as a link names them. */
const TABS = [
  'preflight',
  'keys',
  'notes',
  'feeds',
  'machines',
  'recording',
  'danmaku',
] as const;

/**
 * Setting up a contest's broadcast: a key for OBS with every address and an
 * OBS scene collection filled in, the console on a tablet by QR code, the
 * keys the contest has, and a preflight that says what still keeps the
 * broadcast off air.
 */
export function BroadcastSetup() {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const contestId = Number(/\/contests\/(\d+)\//.exec(`${pathname}/`)?.[1]);
  if (!Number.isInteger(contestId)) {
    return (
      <EmptyState className="p-8">{t('studio.console.noContest')}</EmptyState>
    );
  }
  return <Setup key={contestId} contestId={contestId} />;
}

function Setup({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const broadcast = useBroadcastApi(contestId);
  const consoleLabel = consoleKeyLabel(user?.username ?? '');
  const errorMessage = useErrorMessage();
  const {
    key: consoleKey,
    renew,
    retry,
  } = useConsoleKey(contestId, consoleLabel, broadcast.makeKey);
  const origin = window.location.origin;

  const keysQuery = useLiveQuery({
    queryKey: ['studio', String(contestId), 'keys'],
    queryFn: broadcast.keys,
    pace: KEYS_POLL_MS,
    live: {
      pollOnly: "a key's last use moves with every read an overlay makes",
    },
  });
  const keysState = useQueryState(keysQuery);
  const keys = keysState.status === 'data' ? keysState.data : null;
  const overlayKeys =
    keys?.filter(
      (key) =>
        !key.revoked_at &&
        key.scope === 'overlay' &&
        consoleKeyOwner(key.label) === null,
    ).length ?? 0;

  const [made, setMade] = useState<Made | null>(null);
  const [verdict, setVerdict] = useState<PreflightCheck['state'] | null>(null);
  // With a relay set, the relay's key brings the suggestions key with it;
  // only a site with no relay makes one on its own.
  const studio = useStudioApi(contestId);
  const feedsQuery = useQuery({
    queryKey: ['studio', String(contestId), 'feeds'],
    queryFn: studio.feeds,
  });
  const feedsState = useQueryState(feedsQuery);
  const noRelay = feedsState.status === 'data' && !feedsState.data.relay_url;

  // A link names the tab it leads to: `?tab=machines`.
  const asked = new URLSearchParams(useLocation().search).get('tab');
  const tab = TABS.find((each) => each === asked) ?? 'preflight';

  return (
    <PageLayout
      pageId="studio-setup"
      title={t('studio.setup.title')}
      back={{
        label: t('studio.setup.back'),
        link: <Link to={`/contests/${contestId}/studio`} />,
      }}
      subtitle={<StudioLinks contestId={contestId} />}
      actions={
        <div className="flex flex-wrap gap-2">
          <NewKeyButton contestId={contestId} scope="desk" onMade={setMade} />
          {noRelay ? (
            <NewKeyButton
              contestId={contestId}
              scope="director"
              onMade={setMade}
            />
          ) : null}
          <NewKeyButton
            contestId={contestId}
            scope="overlay"
            onMade={setMade}
          />
        </div>
      }
    >
      <div data-testid="studio-setup">
        <Tabs defaultValue={tab} className="flex min-w-0 flex-col gap-3">
          <TabsList className="max-w-full self-start overflow-x-auto">
            <TabsTrigger value="preflight" className="gap-1.5">
              {verdict ? (
                <span
                  className={`size-2 rounded-full ${MARK[verdict]}`}
                  data-testid="preflight-mark"
                  data-state={verdict}
                  aria-hidden
                />
              ) : null}
              {t('studio.setup.preflight.title')}
            </TabsTrigger>
            <TabsTrigger value="keys">
              {t('studio.setup.keys.title')}
            </TabsTrigger>
            <TabsTrigger value="notes">
              {t('studio.setup.notes.title')}
            </TabsTrigger>
            <TabsTrigger value="feeds">
              {t('studio.setup.feeds.title')}
            </TabsTrigger>
            <TabsTrigger value="machines">
              {t('studio.setup.machines.title')}
            </TabsTrigger>
            <TabsTrigger value="recording">
              {t('studio.setup.recording.title')}
            </TabsTrigger>
            <TabsTrigger value="danmaku">
              {t('studio.setup.danmaku.title')}
            </TabsTrigger>
          </TabsList>
          {/* Kept running under the other tabs, so its mark on the tab stays
              true while a check is being put right there. */}
          <TabsContent
            value="preflight"
            forceMount
            className="grid gap-4 data-[state=inactive]:hidden lg:grid-cols-[minmax(0,1fr)_20rem]"
          >
            <div className="flex min-w-0 flex-col gap-4">
              {consoleKey.state === 'ready' ? (
                <Preflight
                  contestId={contestId}
                  consoleKey={consoleKey.key}
                  renewKey={renew}
                  overlayKeys={keys === null ? null : overlayKeys}
                  onVerdict={setVerdict}
                />
              ) : consoleKey.state === 'failed' ? (
                <section className="flex flex-col gap-2">
                  <h2 className="text-sm font-semibold">
                    {t('studio.setup.preflight.title')}
                  </h2>
                  <KeyFailed
                    message={errorMessage(
                      consoleKey.error,
                      t('studio.console.keyFailed'),
                    )}
                    onRetry={retry}
                  />
                </section>
              ) : null}
            </div>
            <section
              className="flex flex-col items-start gap-2"
              aria-labelledby="studio-tablet"
            >
              <h2 id="studio-tablet" className="text-sm font-semibold">
                {t('studio.setup.tablet.title')}
              </h2>
              <Qr
                text={consoleAddress(origin, contestId)}
                label={t('studio.setup.tablet.qr')}
              />
              <p className="text-xs text-muted-foreground">
                {t('studio.setup.tablet.hint')}
              </p>
              <LoopbackWarning origin={origin} />
            </section>
          </TabsContent>
          <TabsContent value="keys">
            <section
              className="flex flex-col gap-2"
              aria-labelledby="studio-keys"
            >
              <h2 id="studio-keys" className="sr-only">
                {t('studio.setup.keys.title')}
              </h2>
              <QueryView query={keysQuery}>
                {(list) => <KeyList contestId={contestId} keys={list} />}
              </QueryView>
            </section>
          </TabsContent>
          <TabsContent value="notes">
            <DeskNotes contestId={contestId} />
          </TabsContent>
          <TabsContent value="feeds">
            <TeamFeeds
              contestId={contestId}
              relayKey={
                <NewKeyButton
                  contestId={contestId}
                  scope="relay"
                  onMade={setMade}
                />
              }
            />
          </TabsContent>
          <TabsContent value="machines">
            <TeamMachines contestId={contestId} />
          </TabsContent>
          <TabsContent value="recording">
            <RecordingPanel contestId={contestId} />
          </TabsContent>
          <TabsContent value="danmaku">
            <DanmakuSetup contestId={contestId} />
          </TabsContent>
        </Tabs>
      </div>
      {made ? (
        <MadeKeyDialog
          contestId={contestId}
          made={made}
          onClose={() => setMade(null)}
        />
      ) : null}
    </PageLayout>
  );
}

/** A key just made, with the name and scope it was made with. */
interface Made {
  key: string;
  /** The suggestions key made with a relay key, for the relay to run. */
  directorKey?: string;
  label: string;
  scope: BroadcastScope;
}

/** The texts of the dialog that makes a key of each scope. */
const NEW_KEY_TEXT = {
  overlay: {
    action: 'studio.setup.keys.new',
    hint: 'studio.setup.keys.newHint',
    label: 'studio.setup.keys.defaultLabel',
  },
  desk: {
    action: 'studio.setup.keys.newDesk',
    hint: 'studio.setup.keys.newDeskHint',
    label: 'studio.setup.keys.defaultDeskLabel',
  },
  relay: {
    action: 'studio.setup.keys.newRelay',
    hint: 'studio.setup.keys.newRelayHint',
    label: 'studio.setup.keys.defaultRelayLabel',
  },
  director: {
    action: 'studio.setup.keys.newDirector',
    hint: 'studio.setup.keys.newDirectorHint',
    label: 'studio.setup.keys.defaultDirectorLabel',
  },
} as const;

function NewKeyButton({
  contestId,
  scope,
  onMade,
}: {
  contestId: number;
  scope: keyof typeof NEW_KEY_TEXT;
  onMade: (made: Made) => void;
}) {
  const { t } = useTranslation();
  const broadcast = useBroadcastApi(contestId);
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [label, setLabel] = useState('');
  const id = useId();
  const text = NEW_KEY_TEXT[scope];
  const create = useMutation({
    // The relay runs the suggestions too: its install takes both keys, so
    // setting up a relay is one step. The two are made as a pair or not at
    // all: a relay key whose partner failed is revoked, since its text is
    // shown nowhere.
    mutationFn: async (name: string) => {
      if (scope !== 'relay') {
        return { key: await broadcast.makeKey(name, scope) };
      }
      const relay = await broadcast.makeKeyWithId(name, scope);
      try {
        const directorKey = await broadcast.makeKey(name, 'director');
        return { key: relay.key, directorKey };
      } catch (error) {
        await broadcast.revokeKey(relay.id).catch(() => undefined);
        throw error;
      }
    },
    onSuccess: ({ key, directorKey }, name) => {
      setOpen(false);
      setLabel('');
      onMade({ key, directorKey, label: name, scope });
      void queryClient.invalidateQueries({
        queryKey: ['studio', String(contestId), 'keys'],
      });
    },
  });
  const name = label.trim() || t(text.label);
  return (
    <>
      <Button
        type="button"
        variant={scope === 'overlay' ? 'default' : 'outline'}
        onClick={() => setOpen(true)}
      >
        {t(text.action)}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t(text.action)}</DialogTitle>
            <DialogDescription>{t(text.hint)}</DialogDescription>
          </DialogHeader>
          <form
            className="flex flex-col gap-1"
            onSubmit={(event) => {
              event.preventDefault();
              create.mutate(name);
            }}
          >
            <Label htmlFor={id}>{t('studio.setup.keys.label')}</Label>
            <Input
              id={id}
              value={label}
              maxLength={100}
              placeholder={t(text.label)}
              onChange={(event) => setLabel(event.target.value)}
            />
            {create.isError ? (
              <p className="text-sm text-destructive" role="alert">
                {t('studio.console.keyFailed')}
              </p>
            ) : null}
            <DialogFooter className="mt-3">
              <Button type="submit" disabled={create.isPending}>
                {t('studio.setup.keys.make')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </>
  );
}

/** A key just made: its addresses and OBS collection, shown this once. */
function MadeKeyDialog({
  contestId,
  made,
  onClose,
}: {
  contestId: number;
  made: Made;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const origin = window.location.origin;
  const [main, backup] = OVERLAY_SOURCES;
  const [mainCheck, backupCheck] = CHECK_SOURCES;
  const mainUrl = overlayAddress(origin, contestId, made.key, { source: main });
  const backupUrl = overlayAddress(origin, contestId, made.key, {
    source: backup,
  });
  const checkUrl = overlayAddress(origin, contestId, made.key, {
    source: mainCheck,
    check: true,
  });
  const mcUrl = mcAddress(origin, contestId, made.key);
  const [mainDock, backupDock] = DOCK_SOURCES;
  const mainDockUrl = dockAddress(origin, contestId, made.key, mainDock);
  const backupDockUrl = dockAddress(origin, contestId, made.key, backupDock);

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent
        className="max-w-3xl"
        // The key is shown only here: only Done or the close button end it,
        // never a stray Escape or click outside.
        onEscapeKeyDown={(event) => event.preventDefault()}
        onInteractOutside={(event) => event.preventDefault()}
      >
        <DialogHeader>
          <DialogTitle>
            {t('studio.setup.made.title', { label: made.label })}
          </DialogTitle>
          <DialogDescription>
            {made.scope === 'desk'
              ? t('studio.setup.made.onceDesk')
              : made.scope === 'relay'
                ? t('studio.setup.made.onceRelay')
                : made.scope === 'director'
                  ? t('studio.setup.made.onceDirector')
                  : t('studio.setup.made.once')}
          </DialogDescription>
        </DialogHeader>
        {made.scope === 'relay' ? (
          <div className="flex flex-col gap-3" data-testid="relay-commands">
            <LoopbackWarning origin={origin} />
            <Address
              label={t('studio.setup.made.relayInstall')}
              value={relayInstallCommand(origin, contestId)}
            />
            <Address label={t('studio.setup.made.relayKey')} value={made.key} />
            {made.directorKey ? (
              <Address
                label={t('studio.setup.made.relayDirectorKey')}
                value={made.directorKey}
              />
            ) : null}
            <p className="text-xs text-muted-foreground">
              {t('studio.setup.made.relayHint')}
            </p>
            <Address
              label={t('studio.setup.made.relayUninstall')}
              value={relayUninstallCommand(contestId)}
            />
          </div>
        ) : made.scope === 'director' ? (
          <div className="flex flex-col gap-3" data-testid="director-commands">
            <LoopbackWarning origin={origin} />
            <Address
              label={t('studio.setup.made.directorInstall')}
              value={directorInstallCommand(origin, contestId)}
            />
            <Address
              label={t('studio.setup.made.directorKey')}
              value={made.key}
            />
            <p className="text-xs text-muted-foreground">
              {t('studio.setup.made.directorHint')}
            </p>
            <Address
              label={t('studio.setup.made.directorUninstall')}
              value={directorUninstallCommand(contestId)}
            />
          </div>
        ) : made.scope === 'desk' ? (
          <div className="flex flex-col gap-3">
            <LoopbackWarning origin={origin} />
            <div className="flex flex-wrap items-start gap-3">
              <Qr text={mcUrl} label={t('studio.setup.made.mcQr')} />
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <Address label={t('studio.setup.made.mc')} value={mcUrl} />
                <p className="text-xs text-muted-foreground">
                  {t('studio.setup.made.mcHint')}
                </p>
              </div>
            </div>
          </div>
        ) : (
          <div className="flex flex-col gap-3">
            <LoopbackWarning origin={origin} />
            <Address label={t('studio.setup.made.main')} value={mainUrl} />
            <Address label={t('studio.setup.made.backup')} value={backupUrl} />
            <Address label={t('studio.setup.made.check')} value={checkUrl} />
            <div className="flex flex-col gap-1">
              <Address
                label={t('studio.setup.made.dockMain')}
                value={mainDockUrl}
              />
              <Address
                label={t('studio.setup.made.dockBackup')}
                value={backupDockUrl}
              />
              <p className="text-xs text-muted-foreground">
                {t('studio.setup.made.dockHint')}
              </p>
            </div>
            <Address label={t('studio.setup.made.key')} value={made.key} />
            <ObsExport
              contestId={contestId}
              label={made.label}
              addresses={{
                main: { programUrl: mainUrl, checkUrl },
                backup: {
                  programUrl: backupUrl,
                  checkUrl: overlayAddress(origin, contestId, made.key, {
                    source: backupCheck,
                    check: true,
                  }),
                },
              }}
            />
          </div>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            {t('studio.setup.made.done')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** Addresses built on this machine's own name reach nothing else. */
function LoopbackWarning({ origin }: { origin: string }) {
  const { t } = useTranslation();
  if (!isLoopback(origin)) return null;
  return (
    <p
      className="rounded-md border border-amber-500/50 bg-amber-500/10 px-3 py-2 text-xs"
      role="note"
      data-testid="loopback-warning"
    >
      {t('studio.setup.loopback')}
    </p>
  );
}

function KeyList({
  contestId,
  keys,
}: {
  contestId: number;
  keys: BroadcastKey[];
}) {
  const { t } = useTranslation();
  const broadcast = useBroadcastApi(contestId);
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  const [showRevoked, setShowRevoked] = useState(false);
  const switchId = useId();
  const keyName = useKeyName();
  // Each venue screen holds a display key of its own, made and revoked on
  // the Screens page: listed there, and counted here.
  const shown = keys.filter(
    (key) => key.scope !== 'display' && (showRevoked || !key.revoked_at),
  );
  const screenKeys = keys.filter(
    (key) => key.scope === 'display' && !key.revoked_at,
  ).length;
  const revoke = (key: BroadcastKey) =>
    confirm({
      title: t('studio.setup.keys.revokeTitle', { label: keyName(key.label) }),
      description: t(
        `studio.setup.keys.revokeHint.${
          consoleKeyOwner(key.label) !== null ? 'console' : key.scope
        }`,
      ),
      confirmLabel: t('studio.setup.keys.revoke'),
      destructive: true,
      onConfirm: async () => {
        await broadcast.revokeKey(key.id);
        await queryClient.invalidateQueries({
          queryKey: ['studio', String(contestId), 'keys'],
        });
      },
    });

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2">
        <Switch
          id={switchId}
          checked={showRevoked}
          onCheckedChange={setShowRevoked}
        />
        <Label htmlFor={switchId} className="text-sm">
          {t('studio.setup.keys.showRevoked')}
        </Label>
      </div>
      {shown.length === 0 ? (
        <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
          {t('studio.setup.keys.none')}
        </p>
      ) : (
        <ul
          className="max-h-96 divide-y overflow-y-auto rounded-md border"
          aria-label={t('studio.setup.keys.title')}
        >
          {shown.map((key) => (
            <li
              key={key.id}
              className="flex items-center gap-3 px-3 py-2 text-sm"
              data-key-id={key.id}
            >
              <span className="min-w-0 flex-1 truncate font-medium">
                {keyName(key.label)}
              </span>
              <Badge variant="secondary">
                {consoleKeyOwner(key.label) !== null
                  ? t('studio.setup.keys.console')
                  : t(`studio.setup.keys.scope.${key.scope}`)}
              </Badge>
              <span className="shrink-0 font-mono text-xs text-muted-foreground">
                {t('studio.setup.keys.hint', { hint: key.hint })}
              </span>
              <span className="hidden shrink-0 text-xs text-muted-foreground sm:inline">
                {key.last_used_at ? (
                  <Timestamp value={key.last_used_at} format="relative" />
                ) : (
                  t('studio.setup.keys.unused')
                )}
              </span>
              {key.revoked_at ? (
                <Badge variant="outline">
                  {t('studio.setup.keys.revoked')}
                </Badge>
              ) : (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => revoke(key)}
                >
                  {t('studio.setup.keys.revoke')}
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
      {screenKeys > 0 && (
        <p className="text-sm text-muted-foreground">
          {t('studio.setup.keys.screenKeys', { count: screenKeys })}
        </p>
      )}
      {confirmDialog}
    </div>
  );
}

/** A key's label for people: a console's own named in their language. */
function useKeyName() {
  const { t } = useTranslation();
  return (label: string) => {
    const owner = consoleKeyOwner(label);
    return owner === null
      ? label
      : t('studio.console.keyLabel', { name: owner });
  };
}

/** A feed source as the preflight reads it: failing, answered, or not yet. */
function read<T>(
  source: { failed: number | null },
  data: () => T | null,
): PreflightRead<T> {
  if (source.failed !== null) return { failed: source.failed };
  const value = data();
  return value === null ? null : { data: value };
}

const MARK: Record<PreflightCheck['state'], string> = {
  ok: 'bg-emerald-500',
  warn: 'bg-amber-500',
  fail: 'bg-red-600',
  unknown: 'bg-muted-foreground/40',
};

function Preflight({
  contestId,
  consoleKey,
  renewKey,
  overlayKeys,
  onVerdict,
}: {
  contestId: number;
  consoleKey: string;
  renewKey: () => void;
  overlayKeys: number | null;
  /** Told how the checks stand together, each time that changes. */
  onVerdict: (verdict: PreflightCheck['state']) => void;
}) {
  const { t } = useTranslation();
  const broadcast = useBroadcastApi(contestId);
  const feed = useScreenFeed(contestId, consoleKey, {
    withPictures: false,
  });
  // This browser's console key revoked (from the list below, say): make a
  // new one, once, as the console does.
  useEffect(() => {
    if (feed.contest.failed === 401) renewKey();
  }, [feed.contest.failed, renewKey]);
  const now = useServerNow(1_000);
  const sourcesQuery = useLiveQuery({
    queryKey: ['studio', String(contestId), 'sources'],
    queryFn: broadcast.sources,
    pace: SOURCES_POLL_MS,
    live: {
      pollOnly:
        "a source's state follows its overlay's heartbeats, which no event names",
    },
  });
  const sourcesState = useQueryState(sourcesQuery);
  const show = feed.show.data;
  const onAir = useMemo(
    () =>
      show
        ? {
            showing: shotName(resolveShot(show.program, { scene: 'blank' })),
            sinceMs: show.changed_at_ms ?? null,
          }
        : null,
    [show],
  );
  const sources: Source[] | null =
    sourcesState.status === 'data' ? sourcesState.data : null;
  const ranked = sources
    ? bySeverity(
        sources.filter((source) => source.kind === 'overlay'),
        onAir,
        now,
      )
    : null;

  const studio = useStudioApi(contestId);
  const feedsQuery = useQuery({
    queryKey: ['studio', String(contestId), 'feeds'],
    queryFn: studio.feeds,
  });
  const feedsState = useQueryState(feedsQuery);
  const relayStatus = useRelayStatus(contestId).data;
  const relayUrl = feedsQuery.data?.relay_url ?? null;
  const reachable = useRelayReach(relayUrl);
  const captureQuery = useLiveQuery({
    queryKey: ['studio', String(contestId), 'capture'],
    queryFn: studio.capture,
    pace: CAPTURE_POLL_MS,
    live: {
      pollOnly:
        'machines report by beating, with no event: their state moves with time',
    },
  });
  const capture = useQueryState(captureQuery);
  const board = feed.board.data;
  const director = useSuggestions(contestId);
  const checks = preflight({
    overlayKeys: overlayKeys ?? 0,
    sources:
      ranked?.map(({ source, standing }) => ({
        standing,
        release: source.release,
      })) ?? null,
    release: RELEASE,
    board: read(feed.board, () =>
      board ? { teams: board.rows.length, full: board.full } : null,
    ),
    runs: read(feed.runs, () => feed.runs.data),
    started: feedsState.status === 'data' ? feedsState.data.started : null,
    show: read(feed.show, () => show),
    director,
    relay:
      feedsQuery.data && relayStatus
        ? {
            saved: relayUrl,
            heardSecsAgo: relayStatus.heard_secs_ago,
            addresses: relayStatus.addresses,
            reachable,
            secure: window.location.protocol === 'https:',
          }
        : null,
    results:
      feedsState.status === 'data'
        ? {
            results: feedsState.data.results,
            hold: feedsState.data.hold,
            ended: feedsState.data.ended,
            whileHeld: feedsState.data.screens_while_held,
          }
        : null,
    codeLiveWhileRunning:
      capture.status === 'data' &&
      capture.data.started &&
      capture.data.code !== null,
    machines:
      capture.status === 'data' && capture.data.agents.length > 0
        ? {
            attention: troubleFirst(capture.data.agents, capture.data).filter(
              ({ machine, state }) => machineNeedsAttention(machine, state),
            ).length,
            wayland: capture.data.agents.filter((a) => a.report?.wayland)
              .length,
            noTee: capture.data.agents.filter((a) => a.report?.no_tee).length,
            copyLost: capture.data.agents.filter(
              (a) => (a.report?.copy_lost.length ?? 0) > 0,
            ).length,
            fullRate: capture.data.on_demand
              ? capture.data.agents.filter((a) => a.report?.fallback).length
              : 0,
            fullRateWhy: capture.data.on_demand
              ? (capture.data.agents.find((a) => a.report?.fallback)?.report
                  ?.fallback ?? undefined)
              : undefined,
          }
        : undefined,
  }).map((check) =>
    check.id === 'key' && overlayKeys === null
      ? { ...check, state: 'unknown' as const }
      : check,
  );
  const verdict = overall(checks);
  useEffect(() => onVerdict(verdict), [onVerdict, verdict]);

  return (
    <section className="flex flex-col gap-2" aria-labelledby="studio-preflight">
      <div className="flex items-center gap-2">
        <h2 id="studio-preflight" className="text-sm font-semibold">
          {t('studio.setup.preflight.title')}
        </h2>
        <span
          className={`flex items-center gap-1.5 text-sm ${
            verdict === 'ok'
              ? 'text-emerald-700 dark:text-emerald-400'
              : verdict === 'fail'
                ? 'text-red-600 dark:text-red-400'
                : 'text-amber-700 dark:text-amber-400'
          }`}
          data-testid="preflight-verdict"
          data-state={verdict}
        >
          <span
            className={`size-2 rounded-full ${MARK[verdict]}`}
            aria-hidden
          />
          {t(`studio.setup.preflight.verdict.${verdict}`)}
        </span>
      </div>
      <ul className="divide-y rounded-md border">
        {checks.map((check) => (
          <li
            key={check.id}
            className="flex items-start gap-2.5 px-3 py-2 text-sm"
            data-check={check.id}
            data-state={check.state}
          >
            <span
              className={`mt-1.5 size-2 shrink-0 rounded-full ${MARK[check.state]}`}
              aria-hidden
            />
            <div className="min-w-0">
              <div className="font-medium">
                {t(`studio.setup.preflight.${check.id}.label`, check.values)}
              </div>
              {check.state !== 'ok' && check.state !== 'unknown' ? (
                <div className="text-xs text-muted-foreground">
                  {t(
                    `studio.setup.preflight.${check.id}.fix${
                      check.reason ? `.${check.reason}` : ''
                    }`,
                    check.values,
                  )}
                </div>
              ) : check.state === 'ok' && check.reason ? (
                <div className="text-xs text-muted-foreground">
                  {t(
                    `studio.setup.preflight.${check.id}.note.${check.reason}`,
                    check.values,
                  )}
                </div>
              ) : null}
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
