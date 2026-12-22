import {
  API_LIMITS,
  type ApiClient,
  serverNow,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Badge,
  Button,
  DataTable,
  type DataTableColumn,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Textarea,
  Timestamp,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { Pause } from 'lucide-react';
import { useEffect, useState } from 'react';
import { toast } from 'sonner';

import {
  maxMinutes,
  QUICK_MINUTES,
  reopensEndedTime,
  takesMinutes,
  TIME_ACTIONS,
  type TimeAction,
  timeChange,
} from '@/features/admin/participant-time';

// -- Types --

/** A contestant's own time, as the roster reads it (`ParticipantTimeSummary`). */
export type ParticipantTime = {
  start_offset_seconds: number;
  extra_seconds: number;
  paused_seconds: number;
  window: { starts_at: string; ends_at: string; paused_since?: string | null };
};

/** A roster row with its time, when the contest has started. */
export type TimedParticipant = {
  user_id: number;
  username: string;
  display_name: string;
  time?: ParticipantTime | null;
};

/** Whole minutes of `seconds`, rounded to the nearest. */
function minutesOf(seconds: number) {
  return Math.round(seconds / 60);
}

// -- Roster cell --

/**
 * A contestant's own time in the roster: how late they start, their extra
 * time, and whether they stand paused alone. A click opens the change
 * dialog for them.
 */
export function ParticipantTimeCell({
  participant,
  onAdjust,
}: {
  participant: TimedParticipant;
  onAdjust: () => void;
}) {
  const { t } = useTranslation();
  const time = participant.time;
  const late = time ? minutesOf(time.start_offset_seconds) : 0;
  const extra = time ? minutesOf(time.extra_seconds) : 0;
  const paused = !!time?.window.paused_since;
  const plain = late === 0 && extra === 0 && !paused;
  return (
    <button
      type="button"
      aria-label={t('admin.participants.time.adjustFor', {
        username: participant.username,
      })}
      onClick={onAdjust}
      className="flex flex-wrap items-center gap-1 rounded px-1.5 py-0.5 text-left hover:bg-muted"
    >
      {plain && <span className="text-muted-foreground">—</span>}
      {late > 0 && (
        <Badge variant="outline" className="tabular-nums font-normal">
          {t('admin.participants.time.lateBadge', { minutes: String(late) })}
        </Badge>
      )}
      {extra > 0 && (
        <Badge variant="secondary" className="tabular-nums font-normal">
          {t('admin.participants.time.extraBadge', { minutes: String(extra) })}
        </Badge>
      )}
      {paused && (
        <Badge variant="destructive" className="font-normal">
          <Pause className="mr-1 h-3 w-3" />
          {t('admin.participants.time.pausedBadge')}
        </Badge>
      )}
    </button>
  );
}

// -- Change dialog --

/**
 * Changes the own time of one contestant or many at once: extra time (added
 * or set), a late start, or a pause of their own and its resume. One
 * contestant's current time is shown above the change. Every change is
 * logged with its reason.
 */
export function AdjustTimeDialog({
  contestId,
  participants,
  open,
  onOpenChange,
  onDone,
}: {
  contestId: number;
  participants: TimedParticipant[];
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onDone: () => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const errorMessage = useErrorMessage();
  const queryClient = useQueryClient();
  const [action, setAction] = useState<TimeAction>('add_extra_time');
  const [minutes, setMinutes] = useState('');
  const [reason, setReason] = useState('');
  const [saving, setSaving] = useState(false);
  const [confirm, confirmDialog] = useConfirmDialog();
  const single = participants.length === 1 ? participants[0] : null;
  const paused = !!single?.time?.window.paused_since;

  useEffect(() => {
    if (!open) return;
    // A paused contestant is most often opened to be resumed.
    setAction(paused ? 'resume' : 'add_extra_time');
    setMinutes('');
    setReason('');
  }, [open, paused]);

  const change = timeChange(action, minutes);

  /** Applies the change; rejects when the server refuses it. */
  async function send() {
    if (!change) return;
    const { data, error } = await apiClient.POST(
      '/contests/{id}/participants/time',
      {
        params: { path: { id: contestId } },
        body: {
          user_ids: participants.map((p) => p.user_id),
          change,
          reason: reason.trim(),
        },
      },
    );
    if (error) throw error;
    if (data.changed === 0) {
      toast.info(t('toast.participant.timeUnchanged'));
    } else {
      toast.success(
        t('toast.participant.timeChanged', { count: data.changed }),
      );
    }
    void queryClient.invalidateQueries({
      queryKey: ['contest-time-log', contestId],
    });
    onDone();
    onOpenChange(false);
  }

  async function submit() {
    if (!change) return;
    // Time given back to a contestant whose time has run out lets them
    // submit again, which an organizer confirms first.
    const now = serverNow();
    const reopened = participants.filter(
      (p) => p.time && reopensEndedTime(p.time, change, now),
    ).length;
    if (reopened > 0) {
      confirm({
        title: t('admin.participants.time.reopenTitle', { count: reopened }),
        description: t('admin.participants.time.reopenDesc', {
          count: reopened,
        }),
        confirmLabel: t('admin.participants.time.reopenAction'),
        failureMessage: t('toast.participant.timeError'),
        onConfirm: send,
      });
      return;
    }
    setSaving(true);
    try {
      await send();
    } catch (err) {
      toast.error(errorMessage(err, t('toast.participant.timeError')));
    } finally {
      setSaving(false);
    }
  }

  const minutesId = 'participant-time-minutes';
  const reasonId = 'participant-time-reason';
  return (
    <>
      <Dialog open={open} onOpenChange={onOpenChange}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>{t('admin.participants.time.title')}</DialogTitle>
            <DialogDescription>
              {single
                ? single.display_name || single.username
                : t('admin.participants.time.forMany', {
                    count: participants.length,
                  })}
            </DialogDescription>
          </DialogHeader>

          {single?.time && <CurrentTime time={single.time} />}

          <div className="space-y-4">
            <div className="space-y-1.5">
              <Label>{t('admin.participants.time.change')}</Label>
              <Select
                value={action}
                onValueChange={(value) => setAction(value as TimeAction)}
              >
                <SelectTrigger aria-label={t('admin.participants.time.change')}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {TIME_ACTIONS.map((a) => (
                    <SelectItem key={a} value={a}>
                      {t(`admin.participants.time.action.${a}`)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <p className="text-xs text-muted-foreground">
                {t(`admin.participants.time.hint.${action}`)}
              </p>
            </div>

            {takesMinutes(action) && (
              <div className="space-y-1.5">
                <Label htmlFor={minutesId}>
                  {t('admin.participants.time.minutes')}
                </Label>
                <Input
                  id={minutesId}
                  type="number"
                  inputMode="numeric"
                  step={1}
                  min={action === 'add_extra_time' ? -maxMinutes(action) : 0}
                  max={maxMinutes(action)}
                  value={minutes}
                  onChange={(e) => setMinutes(e.target.value)}
                  className="tabular-nums"
                />
                {action === 'add_extra_time' && (
                  <div className="flex flex-wrap gap-1.5">
                    {QUICK_MINUTES.map((m) => (
                      <Button
                        key={m}
                        type="button"
                        variant="outline"
                        size="sm"
                        className="h-7 tabular-nums"
                        onClick={() => setMinutes(String(m))}
                      >
                        {t('admin.participants.time.extraBadge', {
                          minutes: String(m),
                        })}
                      </Button>
                    ))}
                  </div>
                )}
              </div>
            )}

            <div className="space-y-1.5">
              <Label htmlFor={reasonId}>
                {t('admin.participants.time.reason')}
              </Label>
              <Textarea
                id={reasonId}
                rows={2}
                maxLength={API_LIMITS.timeReasonMaxChars}
                value={reason}
                onChange={(e) => setReason(e.target.value)}
                placeholder={t('admin.participants.time.reasonPlaceholder')}
              />
            </div>
          </div>

          <DialogFooter>
            <Button variant="outline" onClick={() => onOpenChange(false)}>
              {t('common.cancel')}
            </Button>
            <Button disabled={!change || saving} onClick={() => void submit()}>
              {t(`admin.participants.time.apply.${action}`)}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {confirmDialog}
    </>
  );
}

/** One contestant's own time as it stands: what moved it, and their window. */
function CurrentTime({ time }: { time: ParticipantTime }) {
  const { t } = useTranslation();
  const rows: [string, React.ReactNode][] = [
    [
      t('admin.participants.time.lateStart'),
      t('admin.participants.time.minutesValue', {
        minutes: String(minutesOf(time.start_offset_seconds)),
      }),
    ],
    [
      t('admin.participants.time.extra'),
      t('admin.participants.time.minutesValue', {
        minutes: String(minutesOf(time.extra_seconds)),
      }),
    ],
    [
      t('admin.participants.time.pausedAlone'),
      t('admin.participants.time.minutesValue', {
        minutes: String(minutesOf(time.paused_seconds)),
      }),
    ],
    [
      t('admin.participants.time.starts'),
      <Timestamp key="s" value={time.window.starts_at} />,
    ],
    [
      t('admin.participants.time.ends'),
      <Timestamp key="e" value={time.window.ends_at} />,
    ],
  ];
  return (
    <div className="rounded-md border bg-muted/30 p-3 text-sm">
      {time.window.paused_since && (
        <p className="mb-2 flex items-center gap-1.5 font-medium text-destructive">
          <Pause className="h-3.5 w-3.5" />
          {t('admin.participants.time.pausedSince')}{' '}
          <Timestamp value={time.window.paused_since} />
        </p>
      )}
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
        {rows.map(([label, value]) => (
          <div key={label} className="contents">
            <dt className="text-muted-foreground">{label}</dt>
            <dd className="tabular-nums">{value}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

// -- Log --

type TimeLogEntry = {
  id: number;
  user_id: number;
  username: string;
  display_name: string;
  kind: 'late_start' | 'extra_time' | 'pause' | 'resume';
  before_seconds?: number | null;
  after_seconds?: number | null;
  reason: string;
  actor_username?: string | null;
  created_at: string;
};

async function fetchTimeLog(
  apiClient: ApiClient,
  contestId: number,
  params: { page: number; per_page: number },
) {
  const { data, error } = await apiClient.GET(
    '/contests/{id}/participants/time-log',
    {
      params: {
        path: { id: contestId },
        query: { page: params.page, per_page: params.per_page },
      },
    },
  );
  if (error) throw error;
  return data;
}

/** What one log entry changed, in words. */
function useDescribeEntry() {
  const { t } = useTranslation();
  return (entry: TimeLogEntry) => {
    const before = String(minutesOf(entry.before_seconds ?? 0));
    const after = String(minutesOf(entry.after_seconds ?? 0));
    switch (entry.kind) {
      case 'late_start':
        return t('admin.participants.time.log.lateStart', { before, after });
      case 'extra_time':
        return t('admin.participants.time.log.extraTime', { before, after });
      case 'pause':
        return t('admin.participants.time.log.pause');
      case 'resume':
        return t('admin.participants.time.log.resume');
    }
  };
}

/**
 * Every change to contestants' own time in the contest, newest first: who,
 * what, by whom, when and why.
 */
export function TimeLogTab({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const describe = useDescribeEntry();
  const columns: DataTableColumn<TimeLogEntry>[] = [
    {
      accessorKey: 'created_at',
      header: t('admin.participants.time.log.when'),
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          <Timestamp value={row.original.created_at} />
        </span>
      ),
    },
    {
      accessorKey: 'username',
      header: t('admin.participants.time.log.who'),
      cell: ({ row }) => (
        <span className="font-medium">{row.original.username}</span>
      ),
    },
    {
      id: 'change',
      header: t('admin.participants.time.log.what'),
      cell: ({ row }) => (
        <span className="tabular-nums">{describe(row.original)}</span>
      ),
    },
    {
      accessorKey: 'actor_username',
      header: t('admin.participants.time.log.by'),
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          {row.original.actor_username ?? '—'}
        </span>
      ),
    },
    {
      accessorKey: 'reason',
      header: t('admin.participants.time.reason'),
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          {row.original.reason || '—'}
        </span>
      ),
    },
  ];
  return (
    <DataTable
      columns={columns}
      queryKey={['contest-time-log', contestId]}
      fetchFn={(api, params) => fetchTimeLog(api, contestId, params)}
      defaultPerPage={20}
      emptyMessage={t('admin.participants.time.log.empty')}
    />
  );
}
