import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import {
  Button,
  ChoiceCards,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
  NumberInput,
  QueryView,
  Textarea,
  Timestamp,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { copyText } from '@broccoli/web-sdk/utils';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Check, Copy } from 'lucide-react';
import { useId, useState } from 'react';

import { useStudioApi } from '../console/api.ts';
import { LIMITS } from '../contract.gen.ts';
import type {
  FullRecordingMode,
  Recording,
  RecordingMode,
} from '../feed/types.ts';
import { noticeText } from './notice.ts';
import {
  deletesFootage,
  estimateOf,
  formatBytes,
  freePercent,
  LOW_FREE_PERCENT,
  recordingState,
  REPLAY_KEEP_MINUTES,
  tight,
} from './recording.ts';

/** How often recording is read: the relay measures its disk every 30 s. */
const RECORDING_POLL_MS = 10_000;

const recordingKey = (contestId: number) =>
  ['studio', String(contestId), 'recording'] as const;

/** The choice the page offers first: nothing, replays, or keeping feeds
    for days (`full`, then which feeds). */
type Plan = 'off' | 'replays' | 'full';
const PLANS: readonly Plan[] = ['off', 'replays', 'full'];
const FULL: readonly FullRecordingMode[] = ['webcams', 'screens', 'both'];

const planOf = (mode: RecordingMode): Plan =>
  mode === 'off' || mode === 'replays' ? mode : 'full';

/**
 * Recording on the relay: what it records, for how long, how it stands on
 * the relay's disk, the line contestants are told, and deleting it all.
 */
export function RecordingPanel({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const studio = useStudioApi(contestId);
  const query = useLiveQuery({
    queryKey: recordingKey(contestId),
    queryFn: studio.recording,
    pace: RECORDING_POLL_MS,
    // A change of the setting, or a delete asked, is told to the staff at
    // once. What the relay records now and its disk arrive in its report
    // every few seconds, which no event tells: the pace stays while live.
    live: {
      channel: contestChannel(contestId),
      topics: 'studio.recording',
      spreadMs: 0,
      livePace: null,
    },
  });
  return (
    <section
      className="flex flex-col gap-3"
      aria-labelledby="studio-recording"
      data-testid="recording"
    >
      <h2 id="studio-recording" className="sr-only">
        {t('studio.setup.recording.title')}
      </h2>
      <p className="text-xs text-muted-foreground">
        {t('studio.setup.recording.hint')}
      </p>
      <QueryView query={query}>
        {(view) => (
          <>
            <Status view={view} />
            <Warnings view={view} />
            <div className="grid items-start gap-3 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
              <Setting
                key={`${view.mode}:${view.chosen}:${view.retention_days}`}
                contestId={contestId}
                view={view}
              />
              <div className="flex min-w-0 flex-col gap-3">
                <Notice view={view} />
                <DeleteAll contestId={contestId} view={view} />
              </div>
            </div>
            <Opened view={view} />
          </>
        )}
      </QueryView>
    </section>
  );
}

function useSetRecording(contestId: number) {
  const queryClient = useQueryClient();
  return (view: Recording) =>
    queryClient.setQueryData(recordingKey(contestId), view);
}

/** One strip of what the relay does now and what its disk holds. */
function Status({ view }: { view: Recording }) {
  const { t } = useTranslation();
  const state = recordingState(view);
  const free = freePercent(view);
  const cells: { label: string; value: React.ReactNode; testId: string }[] = [
    {
      label: t('studio.setup.recording.now'),
      value: t(`studio.setup.recording.state.${state}`),
      testId: 'recording-state',
    },
    {
      label: t('studio.setup.recording.window'),
      value: (
        <>
          <Timestamp value={view.window_start_ms} format="time" />
          {' – '}
          <Timestamp value={view.window_end_ms} format="time" />
          <Timestamp
            value={view.window_start_ms}
            format="date"
            className="block text-xs font-normal text-muted-foreground"
          />
        </>
      ),
      testId: 'recording-window',
    },
    {
      label: t('studio.setup.recording.onDisk'),
      value: view.disk ? formatBytes(view.disk.recorded_bytes) : '—',
      testId: 'recording-on-disk',
    },
    {
      label: t('studio.setup.recording.free'),
      value:
        view.disk && free !== null
          ? t('studio.setup.recording.freeOf', {
              free: formatBytes(view.disk.free_bytes),
              percent: Math.floor(free),
            })
          : '—',
      testId: 'recording-free',
    },
    {
      label: t('studio.setup.recording.due'),
      value:
        view.due_ms === null ? (
          '—'
        ) : (
          <Timestamp
            value={view.due_ms}
            format={view.mode === 'replays' ? 'time' : 'date'}
          />
        ),
      testId: 'recording-due',
    },
  ];
  return (
    <dl className="grid grid-cols-2 divide-x divide-y rounded-md border sm:grid-cols-5 sm:divide-y-0">
      {cells.map((cell) => (
        <div key={cell.testId} className="min-w-0 px-3 py-2">
          <dt className="text-xs text-muted-foreground">{cell.label}</dt>
          <dd
            className="truncate text-sm font-semibold"
            data-testid={cell.testId}
          >
            {cell.value}
          </dd>
        </div>
      ))}
    </dl>
  );
}

const NOTE =
  'rounded-md border border-amber-500/50 bg-amber-500/10 px-2 py-1 text-xs';

/** What needs staff: a full disk, files past due, no word from the relay. */
function Warnings({ view }: { view: Recording }) {
  const { t } = useTranslation();
  const free = freePercent(view);
  return (
    <>
      {view.stopped_for_space ? (
        <p className={NOTE} role="note" data-testid="recording-no-space">
          {t('studio.setup.recording.noSpace')}
        </p>
      ) : free !== null && free < LOW_FREE_PERCENT ? (
        <p className={NOTE} role="note" data-testid="recording-low-space">
          {t('studio.setup.recording.lowSpace', { percent: free.toFixed(1) })}
        </p>
      ) : null}
      {view.overdue && view.due_ms !== null ? (
        <p className={NOTE} role="note" data-testid="recording-overdue">
          {t('studio.setup.recording.overdue')}{' '}
          <Timestamp value={view.due_ms} format="date" />
        </p>
      ) : null}
      {view.mode !== 'off' && view.disk === null ? (
        <p className={NOTE} role="note" data-testid="recording-no-relay">
          {t('studio.setup.recording.noDisk')}
        </p>
      ) : null}
    </>
  );
}

/** What is recorded and for how long, with what it takes on disk. */
function Setting({ contestId, view }: { contestId: number; view: Recording }) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setRecording = useSetRecording(contestId);
  const [mode, setMode] = useState<RecordingMode>(view.mode);
  const [days, setDays] = useState<number | undefined>(view.retention_days);
  const [confirm, confirmDialog] = useConfirmDialog();
  const labelId = useId();
  const fullId = useId();
  const daysId = useId();
  const plan = planOf(mode);
  // Back to keeping feeds for days picks what was kept last, else webcams.
  const lastFull: FullRecordingMode =
    planOf(view.mode) === 'full' ? (view.mode as FullRecordingMode) : 'webcams';
  const choosePlan = (next: Plan) => setMode(next === 'full' ? lastFull : next);
  const save = useMutation({
    mutationFn: () =>
      studio.saveRecording({
        mode,
        retention_days: days ?? view.retention_days,
      }),
    onSuccess: (saved) => {
      setRecording(saved);
      toast.success(t('studio.setup.recording.saved'));
    },
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.recording.failed'))),
  });
  // Until staff save, the default stands unsaved: saving it as it is
  // makes it their choice.
  const changed =
    !view.chosen ||
    mode !== view.mode ||
    (plan === 'full' && days !== view.retention_days);
  const estimate = estimateOf(view, mode);
  const onSave = () => {
    if (deletesFootage(view, mode, days ?? view.retention_days)) {
      confirm({
        title: t('studio.setup.recording.shortenTitle'),
        description:
          mode === 'replays'
            ? t('studio.setup.recording.shortenReplays', {
                minutes: REPLAY_KEEP_MINUTES,
              })
            : t('studio.setup.recording.shortenDays', {
                days: days ?? view.retention_days,
              }),
        confirmLabel: t('studio.setup.recording.shortenConfirm'),
        destructive: true,
        onConfirm: () => save.mutateAsync(),
      });
      return;
    }
    if (plan !== 'full' || planOf(view.mode) === 'full') {
      save.mutate();
      return;
    }
    // Keeping feeds for days puts terabytes on the relay: say how much
    // first.
    confirm({
      title: t('studio.setup.recording.turnOnTitle'),
      description: (
        <span className="flex flex-col gap-2">
          <span>
            {t('studio.setup.recording.turnOnEstimate', {
              size: formatBytes(estimate),
              machines: view.machines,
            })}
          </span>
          <span>
            {view.disk
              ? t('studio.setup.recording.turnOnFree', {
                  free: formatBytes(view.disk.free_bytes),
                })
              : t('studio.setup.recording.noDisk')}
          </span>
          {tight(view, mode) ? (
            <span className={NOTE}>{t('studio.setup.recording.tight')}</span>
          ) : null}
        </span>
      ),
      confirmLabel: t('studio.setup.recording.turnOn'),
      onConfirm: () => save.mutateAsync(),
    });
  };
  return (
    <div className="flex min-w-0 flex-col gap-3 rounded-md border p-3">
      <h3 id={labelId} className="text-sm font-semibold">
        {t('studio.setup.recording.record')}
      </h3>
      <ChoiceCards
        aria-labelledby={labelId}
        columns={3}
        value={plan}
        onChange={choosePlan}
        options={PLANS.map((value) => ({
          value,
          title: t(`studio.setup.recording.plan.${value}`, {
            minutes: REPLAY_KEEP_MINUTES,
          }),
          note:
            value === 'replays' ? (
              <span data-testid="estimate-replays">
                {t('studio.setup.recording.about', {
                  size: formatBytes(estimateOf(view, 'replays')),
                })}
              </span>
            ) : undefined,
        }))}
      />
      {!view.chosen ? (
        <p
          className="text-xs text-muted-foreground"
          data-testid="recording-default"
        >
          {t(
            view.mode === 'replays'
              ? 'studio.setup.recording.defaultReplays'
              : 'studio.setup.recording.defaultOff',
          )}
        </p>
      ) : null}
      {plan === 'full' ? (
        <>
          <h4 id={fullId} className="text-xs font-semibold">
            {t('studio.setup.recording.fullWhich')}
          </h4>
          <ChoiceCards
            aria-labelledby={fullId}
            columns={3}
            value={mode as FullRecordingMode}
            onChange={setMode}
            options={FULL.map((value) => ({
              value,
              title: t(`studio.setup.recording.mode.${value}`),
              note: (
                <span data-testid={`estimate-${value}`}>
                  {t('studio.setup.recording.about', {
                    size: formatBytes(estimateOf(view, value)),
                  })}
                </span>
              ),
            }))}
          />
        </>
      ) : null}
      <p
        className={
          tight(view, mode)
            ? 'text-xs text-amber-700 dark:text-amber-400'
            : 'text-xs text-muted-foreground'
        }
        data-testid="recording-estimate"
      >
        {plan === 'off'
          ? t('studio.setup.recording.offHint')
          : plan === 'replays'
            ? t('studio.setup.recording.replaysHint', {
                size: formatBytes(estimate),
                machines: view.machines,
                minutes: REPLAY_KEEP_MINUTES,
              })
            : t('studio.setup.recording.estimate', {
                size: formatBytes(estimate),
                machines: view.machines,
                free: view.disk ? formatBytes(view.disk.free_bytes) : '—',
              })}
      </p>
      <div className="flex flex-wrap items-end gap-3">
        {plan === 'full' ? (
          <div className="flex flex-col gap-1">
            <Label htmlFor={daysId} className="text-xs">
              {t('studio.setup.recording.keep')}
            </Label>
            <NumberInput
              id={daysId}
              value={days}
              onChange={setDays}
              min={1}
              max={LIMITS.RETENTION_MAX_DAYS}
              integer
              unit={t('studio.setup.recording.days')}
              className="w-32"
            />
          </div>
        ) : null}
        <Button
          type="button"
          disabled={!changed || days === undefined || save.isPending}
          onClick={onSave}
        >
          {t('studio.setup.recording.save')}
        </Button>
      </div>
      {plan === 'full' ? (
        <p className="text-xs text-muted-foreground">
          {t('studio.setup.recording.keepHint')}
        </p>
      ) : null}
      {confirmDialog}
    </div>
  );
}

/** The line for the contest's rules, as contestants also see it. */
function Notice({ view }: { view: Recording }) {
  const { t } = useTranslation();
  const id = useId();
  const [copied, setCopied] = useState(false);
  const text = noticeText(t, {
    // The rules are written before any machine enrols, so a recording staff
    // chose is worded all the same.
    capture: view.machines > 0 || (view.chosen && view.mode !== 'off'),
    mode: view.mode,
    retention_days: view.retention_days,
    activity: view.activity,
  });
  const copy = async () => {
    if (await copyText(text)) {
      setCopied(true);
      return;
    }
    const field = document.getElementById(id) as HTMLTextAreaElement | null;
    field?.select();
    toast.info(t('studio.setup.copyByHand'));
  };
  return (
    <div className="flex flex-col gap-2 rounded-md border p-3">
      <div className="flex items-center justify-between gap-2">
        <Label htmlFor={id} className="text-sm font-semibold">
          {t('studio.setup.recording.notice')}
        </Label>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={!text}
          onClick={() => void copy()}
        >
          {copied ? <Check /> : <Copy />}
          {t('studio.setup.recording.copy')}
        </Button>
      </div>
      <Textarea
        id={id}
        readOnly
        rows={2}
        value={text}
        className="field-sizing-content resize-none text-sm"
        data-testid="recording-notice"
        onFocus={(event) => event.target.select()}
      />
      <p className="text-xs text-muted-foreground">
        {t('studio.setup.recording.noticeHint')}
      </p>
    </div>
  );
}

/** Who opened which team's recordings, newest first. */
function Opened({ view }: { view: Recording }) {
  const { t } = useTranslation();
  return (
    <section className="flex flex-col gap-2" aria-labelledby="studio-opened">
      <h3 id="studio-opened" className="text-sm font-semibold">
        {t('studio.setup.recording.opened')}
      </h3>
      {view.playbacks.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t('studio.setup.recording.openedNone')}
        </p>
      ) : (
        <ul
          className="max-h-80 divide-y overflow-y-auto rounded-md border"
          data-testid="recording-opened"
        >
          {view.playbacks.map((entry, index) => (
            <li
              // Two openings can share a millisecond; the list only grows
              // at the top.
              key={`${entry.at_ms}:${entry.user_id}:${entry.viewer}:${index}`}
              className="flex items-baseline gap-3 px-3 py-2 text-sm"
            >
              <Timestamp
                value={entry.at_ms}
                className="shrink-0 tabular-nums text-muted-foreground"
              />
              <span className="min-w-0 truncate">
                {t('studio.setup.recording.openedBy', {
                  // A replay on air is logged as `replay`, not a person.
                  viewer:
                    entry.viewer === 'replay'
                      ? t('studio.setup.recording.replayViewer')
                      : entry.viewer,
                  team:
                    entry.display_name ?? t('studio.setup.recording.goneTeam'),
                })}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/**
 * Relays no longer in use that still hold recordings: a delete reaches one
 * only when it runs again, so staff see where footage is left, and say when
 * they deleted it there by hand.
 */
function LeftOn({ contestId, view }: { contestId: number; view: Recording }) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setRecording = useSetRecording(contestId);
  const forget = useMutation({
    mutationFn: studio.forgetRecordingRelay,
    onSuccess: setRecording,
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.recording.failed'))),
  });
  if (view.left_on.length === 0) return null;
  return (
    <div
      className={`${NOTE} flex flex-col gap-1`}
      role="note"
      data-testid="recording-left-on"
    >
      <p>
        {t('studio.setup.recording.leftOn', {
          path: `/var/lib/broccoli-feeds/c${contestId}/recordings`,
        })}
      </p>
      <ul className="flex flex-col gap-1">
        {view.left_on.map((relay) => (
          <li
            key={relay.instance}
            className="flex flex-wrap items-center gap-x-2"
          >
            <span className="break-all font-mono">{relay.name || '—'}</span>
            <span>{formatBytes(relay.recorded_bytes)}</span>
            <Timestamp value={relay.reported_ms} />
            <Button
              type="button"
              variant="link"
              size="sm"
              className="h-auto p-0 text-xs"
              disabled={forget.isPending}
              onClick={() => forget.mutate(relay.instance)}
            >
              {t('studio.setup.recording.leftOnDone')}
            </Button>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** Deletes every recording, once the person types the word to confirm. */
function DeleteAll({
  contestId,
  view,
}: {
  contestId: number;
  view: Recording;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const setRecording = useSetRecording(contestId);
  const [open, setOpen] = useState(false);
  const [typed, setTyped] = useState('');
  const word = t('studio.setup.recording.deleteWord');
  const inputId = useId();
  const remove = useMutation({
    mutationFn: studio.deleteRecordings,
    onSuccess: (deleted) => {
      setRecording(deleted);
      setOpen(false);
      setTyped('');
    },
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.recording.failed'))),
  });
  return (
    <div className="flex flex-col gap-2 rounded-md border p-3">
      <h3 className="text-sm font-semibold">
        {t('studio.setup.recording.deleteTitle')}
      </h3>
      <p
        className="text-xs text-muted-foreground"
        data-testid="recording-remains"
      >
        {view.delete_pending
          ? t('studio.setup.recording.deleting')
          : view.disk
            ? t('studio.setup.recording.remains', {
                size: formatBytes(view.disk.recorded_bytes),
              })
            : t('studio.setup.recording.noDisk')}
      </p>
      {view.deleted_ms !== null ? (
        <p
          className="text-xs text-muted-foreground"
          data-testid="recording-deleted"
        >
          {t('studio.setup.recording.deletedBy', {
            user: view.deleted_by ?? '',
          })}{' '}
          <Timestamp value={view.deleted_ms} />
        </p>
      ) : null}
      <LeftOn contestId={contestId} view={view} />
      <Button
        type="button"
        variant="destructive"
        size="sm"
        className="self-start"
        disabled={view.delete_pending}
        onClick={() => setOpen(true)}
      >
        {t('studio.setup.recording.delete')}
      </Button>
      <Dialog
        open={open}
        onOpenChange={(next) => {
          setOpen(next);
          if (!next) setTyped('');
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t('studio.setup.recording.deleteTitle')}</DialogTitle>
            <DialogDescription>
              {t('studio.setup.recording.deleteHint')}
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col gap-1">
            <Label htmlFor={inputId} className="text-xs">
              {t('studio.setup.recording.typeToDelete', { word })}
            </Label>
            <Input
              id={inputId}
              value={typed}
              autoComplete="off"
              onChange={(event) => setTyped(event.target.value)}
            />
          </div>
          <DialogFooter>
            <Button
              type="button"
              variant="ghost"
              onClick={() => setOpen(false)}
            >
              {t('studio.setup.recording.cancel')}
            </Button>
            <Button
              type="button"
              variant="destructive"
              disabled={typed.trim() !== word || remove.isPending}
              onClick={() => remove.mutate()}
            >
              {t('studio.setup.recording.delete')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
