import {
  API_LIMITS,
  type ApiClient,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  Button,
  DataTable,
  type DataTableColumn,
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
  PaginatedList,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
  Textarea,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ArrowRight, Undo2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { toast } from 'sonner';

import { SeatingIssues } from '@/features/admin/components/SeatChart';
import {
  type BatchAction,
  batchAction,
  type BatchKeptReason,
  type BatchResult,
  type BatchSummary,
  type BatchTargets,
  clashesMade,
  parseUsernameList,
  type Placement,
} from '@/features/admin/participant-batch';
import type { SeatedTeam } from '@/features/admin/seat-plan';

const PAGE = 50;

async function runBatch(
  apiClient: ApiClient,
  contestId: number,
  targets: BatchTargets,
  action: BatchAction,
  dryRun: boolean,
) {
  return apiClient.POST('/contests/{id}/participants/batch', {
    params: { path: { id: contestId } },
    body: { targets, action, dry_run: dryRun },
  });
}

async function undoBatch(
  apiClient: ApiClient,
  contestId: number,
  batchId: number,
  dryRun: boolean,
) {
  return apiClient.POST('/contests/{id}/participants/batches/{batch_id}/undo', {
    params: { path: { id: contestId, batch_id: batchId } },
    body: { dry_run: dryRun },
  });
}

function useRefreshRoster(contestId: number) {
  const announceChange = useAnnounceChange();
  return () => {
    void announceChange('participants', { contest: contestId });
  };
}

/**
 * "Hall B · B12", or what to say when they sit nowhere or are not enrolled;
 * with the machine's hostname too when `other`, the other side of the
 * change, has a different one.
 */
function placementLabel(
  p: Placement | null | undefined,
  other: Placement | null | undefined,
  labels: { notEnrolled: string; noSeat: string },
) {
  if (!p) return labels.notEnrolled;
  const machine = other && p.machine !== other.machine ? p.machine : null;
  return [p.room, p.seat, machine].filter(Boolean).join(' · ') || labels.noSeat;
}

function useKeptReason() {
  const { t } = useTranslation();
  return (reason: BatchKeptReason) => {
    switch (reason) {
      case 'not_enrolled':
        return t('admin.batch.kept.not_enrolled');
      case 'has_activity':
        return t('admin.batch.kept.has_activity');
      case 'account_deleted':
        return t('admin.batch.kept.account_deleted');
      case 'already_enrolled':
        return t('admin.batch.kept.already_enrolled');
      case 'moved_since':
        return t('admin.batch.kept.moved_since');
    }
  };
}

/** One strip of counts: what a batch changes, leaves and cannot find. */
function BatchCounts({ result }: { result: BatchResult }) {
  const { t } = useTranslation();
  const cells = [
    [
      result.applied ? t('admin.batch.changed') : t('admin.batch.willChange'),
      result.changes.length,
    ],
    [t('admin.batch.unchanged'), result.unchanged.length],
    [t('admin.batch.keptCount'), result.kept.length],
    [t('admin.batch.notFound'), result.not_found.length],
  ] as const;
  // Picked rows always name an account, so "not found" shows only when a
  // batch named usernames that have none.
  const shown = result.not_found.length > 0 ? cells : cells.slice(0, 3);
  return (
    <div
      className={cn(
        'grid grid-cols-2 divide-x divide-y rounded-md border sm:divide-y-0',
        shown.length === 4 ? 'sm:grid-cols-4' : 'sm:grid-cols-3',
      )}
    >
      {shown.map(([label, value]) => (
        <div key={label} className="px-3 py-2">
          <p className="text-xs text-muted-foreground">{label}</p>
          <p className="text-lg font-semibold tabular-nums">{value}</p>
        </div>
      ))}
    </div>
  );
}

/**
 * Everything a batch does or did: the counts, every contestant it changes
 * with where they sit before and after, and those it keeps and why.
 */
export function BatchOutcome({ result }: { result: BatchResult }) {
  const { t } = useTranslation();
  const format = useFormat();
  const keptReason = useKeptReason();
  const labels = {
    notEnrolled: t('admin.batch.notEnrolledPlacement'),
    noSeat: t('admin.batch.noSeat'),
  };
  return (
    <div className="space-y-3">
      <BatchCounts result={result} />
      {result.changes.length > 0 && (
        <div className="overflow-hidden rounded-md border [&_nav]:mt-0 [&_nav]:border-t [&_nav]:px-3 [&_nav]:py-2">
          <div className="border-b bg-muted/40 px-3 py-2 text-sm font-semibold">
            {result.applied
              ? t('admin.batch.changed')
              : t('admin.batch.willChange')}
          </div>
          <PaginatedList items={result.changes} pageSize={PAGE}>
            {(page) => (
              <div className="max-h-72 overflow-y-auto">
                <table className="w-full text-sm">
                  <thead>
                    <tr className={TABLE_HEAD_ROW}>
                      <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
                      <th className={TABLE_HEAD_CELL}>
                        {t('auth.displayName')}
                      </th>
                      <th className={TABLE_HEAD_CELL}>
                        {t('admin.batch.change')}
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {page.map((c) => (
                      <tr key={c.user_id} className="border-b last:border-0">
                        <td className="px-3 py-2 font-medium">{c.username}</td>
                        <td className="px-3 py-2 text-muted-foreground">
                          {c.display_name}
                        </td>
                        <td className="px-3 py-2">
                          <span className="inline-flex flex-wrap items-center gap-1.5">
                            <span className="text-muted-foreground">
                              {placementLabel(c.before, c.after, labels)}
                            </span>
                            <ArrowRight
                              aria-hidden
                              className="h-3.5 w-3.5 text-muted-foreground"
                            />
                            <span>
                              {placementLabel(c.after, c.before, labels)}
                            </span>
                          </span>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </PaginatedList>
        </div>
      )}
      {result.kept.length > 0 && (
        <div className="overflow-hidden rounded-md border [&_nav]:mt-0 [&_nav]:border-t [&_nav]:px-3 [&_nav]:py-2">
          <div className="border-b bg-muted/40 px-3 py-2 text-sm font-semibold">
            {t('admin.batch.keptTitle')}
          </div>
          <PaginatedList items={result.kept} pageSize={PAGE}>
            {(page) => (
              <ul className="max-h-60 divide-y overflow-y-auto text-sm">
                {page.map((k) => (
                  <li key={k.user_id} className="flex gap-3 px-3 py-2">
                    <span className="font-medium">{k.username}</span>
                    <span className="text-muted-foreground">
                      {keptReason(k.reason)}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </PaginatedList>
        </div>
      )}
      {result.not_found.length > 0 && (
        <div className="rounded-md border px-3 py-2 text-sm">
          <p className="font-semibold">{t('admin.batch.notFoundTitle')}</p>
          <p className="mt-1 max-h-24 overflow-y-auto break-words text-muted-foreground">
            {format.list(result.not_found)}
          </p>
        </div>
      )}
    </div>
  );
}

/**
 * Undoes batch `batchId` once it is set: previews the undo, and applies it
 * from the preview.
 */
export function UndoBatchDialog({
  contestId,
  participants,
  batchId,
  onClose,
  onUndone,
}: {
  contestId: number;
  /** Everyone enrolled, to see where the undo puts its teams among them. */
  participants: readonly SeatedTeam[];
  /** The batch to undo; `null` keeps the dialog closed. */
  batchId: number | null;
  onClose: () => void;
  onUndone?: () => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const errorMessage = useErrorMessage();
  const refresh = useRefreshRoster(contestId);
  const [preview, setPreview] = useState<BatchResult | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setPreview(null);
    if (batchId === null) return;
    let live = true;
    void undoBatch(apiClient, contestId, batchId, true).then(
      ({ data, error }) => {
        if (!live) return;
        if (error || !data) {
          toast.error(errorMessage(error, t('admin.batch.undoError')));
          onClose();
          return;
        }
        setPreview(data);
      },
    );
    return () => {
      live = false;
    };
    // The preview is read again only for another batch.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [batchId]);

  async function apply() {
    if (batchId === null) return;
    setBusy(true);
    const { data, error } = await undoBatch(
      apiClient,
      contestId,
      batchId,
      false,
    );
    setBusy(false);
    if (error || !data) {
      toast.error(errorMessage(error, t('admin.batch.undoError')));
      return;
    }
    toast.success(t('admin.batch.undone', { count: data.changes.length }));
    refresh();
    onUndone?.();
    onClose();
  }

  return (
    <Dialog
      open={batchId !== null && preview !== null}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
    >
      <DialogContent className="flex max-h-[90vh] max-w-3xl flex-col">
        <DialogHeader>
          <DialogTitle>{t('admin.batch.undoTitle')}</DialogTitle>
        </DialogHeader>
        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto">
          {preview && (
            <>
              <SeatingIssues seating={clashesMade(participants, preview)} />
              <BatchOutcome result={preview} />
            </>
          )}
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button
            disabled={busy || (preview?.changes.length ?? 0) === 0}
            onClick={() => void apply()}
          >
            {t('admin.batch.undoConfirm', {
              count: preview?.changes.length ?? 0,
            })}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** The history's Undo for one batch. */
function UndoBatchButton({
  contestId,
  participants,
  batchId,
}: {
  contestId: number;
  participants: readonly SeatedTeam[];
  batchId: number;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="sm" variant="outline" onClick={() => setOpen(true)}>
        <Undo2 className="mr-1.5 h-3.5 w-3.5" />
        {t('admin.batch.undo')}
      </Button>
      <UndoBatchDialog
        contestId={contestId}
        participants={participants}
        batchId={open ? batchId : null}
        onClose={() => setOpen(false)}
      />
    </>
  );
}

/** What the roster's bulk bar does to the contestants picked. */
export type BulkKind = 'move_room' | 'clear_seats' | 'unenroll';

function bulkAction(kind: BulkKind, room: string): BatchAction {
  switch (kind) {
    case 'move_room':
      return batchAction('move_room', room, '');
    case 'clear_seats':
      return batchAction('set_seat', '', '');
    case 'unenroll':
      return batchAction('unenroll', '', '');
  }
}

/**
 * One bulk action on the contestants picked in the roster: a room move asks
 * for the room first; every action shows what it changes before it is
 * applied. Once applied, the toast offers to undo it.
 */
export function BulkActionDialog({
  contestId,
  participants,
  targets,
  kind,
  onClose,
  onApplied,
}: {
  contestId: number;
  /** Everyone enrolled, to see where a move puts its teams among them. */
  participants: readonly SeatedTeam[];
  targets: BatchTargets;
  /** The action; `null` keeps the dialog closed. */
  kind: BulkKind | null;
  onClose: () => void;
  /** Called with the applied batch and how many it changed, to offer its undo. */
  onApplied: (batchId: number | null, count: number) => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const errorMessage = useErrorMessage();
  const refresh = useRefreshRoster(contestId);
  const [room, setRoom] = useState('');
  const [busy, setBusy] = useState<'previewing' | 'applying' | null>(null);
  const [errorMsg, setErrorMsg] = useState('');
  // The change that was previewed with what it does, so that applying makes
  // that change and no other.
  const [previewed, setPreviewed] = useState<{
    targets: BatchTargets;
    action: BatchAction;
    result: BatchResult;
  } | null>(null);
  // Counts what the dialog has asked for: an answer to anything but the
  // latest is for a room or an action no longer shown, and is dropped.
  const latest = useRef(0);

  /** Drops the preview, and the answer to one still being read. */
  function reset() {
    latest.current += 1;
    setBusy(null);
    setErrorMsg('');
    setPreviewed(null);
  }

  async function showPreview(action: BatchAction) {
    reset();
    const asked = latest.current;
    setBusy('previewing');
    const { data, error } = await runBatch(
      apiClient,
      contestId,
      targets,
      action,
      true,
    );
    if (asked !== latest.current) return;
    setBusy(null);
    if (error || !data) {
      setErrorMsg(errorMessage(error, t('admin.batch.error')));
      return;
    }
    setPreviewed({ targets, action, result: data });
  }

  async function apply() {
    if (!previewed) return;
    setBusy('applying');
    setErrorMsg('');
    const { data, error } = await runBatch(
      apiClient,
      contestId,
      previewed.targets,
      previewed.action,
      false,
    );
    setBusy(null);
    if (error || !data) {
      setErrorMsg(errorMessage(error, t('admin.batch.error')));
      return;
    }
    refresh();
    onApplied(data.batch_id ?? null, data.changes.length);
    onClose();
  }

  useEffect(() => {
    setRoom('');
    // Nothing to ask first: what it changes shows straight away.
    if (kind === 'clear_seats' || kind === 'unenroll') {
      void showPreview(bulkAction(kind, ''));
    } else reset();
    // A new action reads its own preview.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [kind]);

  if (kind === null) return null;
  const title = {
    move_room: t('admin.batch.action.move_room'),
    clear_seats: t('admin.batch.action.clear_seats'),
    unenroll: t('admin.batch.action.unenroll'),
  }[kind];
  const preview = previewed?.result ?? null;
  const count = preview?.changes.length ?? 0;
  const clashes =
    kind === 'move_room' && preview ? clashesMade(participants, preview) : null;

  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
    >
      <DialogContent className="flex max-h-[90vh] max-w-3xl flex-col">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
        </DialogHeader>
        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-0.5">
          {kind === 'move_room' && (
            <form
              className="flex flex-wrap items-end gap-2"
              onSubmit={(e) => {
                e.preventDefault();
                void showPreview(bulkAction(kind, room));
              }}
            >
              <div className="min-w-48 flex-1 space-y-1.5">
                <Label htmlFor="batch-room">
                  {t('admin.participants.room')}
                </Label>
                <Input
                  id="batch-room"
                  autoFocus
                  value={room}
                  disabled={busy === 'applying'}
                  maxLength={API_LIMITS.seatFieldMaxChars}
                  onChange={(e) => {
                    setRoom(e.target.value);
                    reset();
                  }}
                />
              </div>
              <Button
                type="submit"
                variant="outline"
                disabled={busy !== null || !room.trim()}
              >
                {t('admin.batch.preview')}
              </Button>
              <p className="w-full text-xs text-muted-foreground">
                {t('admin.batch.hint.move_room')}
              </p>
            </form>
          )}
          {kind === 'clear_seats' && (
            <p className="text-sm text-muted-foreground">
              {t('admin.batch.hint.clear_seats')}
            </p>
          )}
          {kind === 'unenroll' && (
            <p className="text-sm text-muted-foreground">
              {t('admin.batch.hint.unenroll')}
            </p>
          )}
          {errorMsg && (
            <div className="rounded-md border border-destructive/20 bg-destructive/10 px-4 py-3 text-sm text-destructive">
              {errorMsg}
            </div>
          )}
          {clashes && <SeatingIssues seating={clashes} />}
          {preview && <BatchOutcome result={preview} />}
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button
            disabled={busy !== null || count === 0}
            variant={kind === 'unenroll' ? 'destructive' : 'default'}
            onClick={() => void apply()}
          >
            {kind === 'unenroll'
              ? t('admin.batch.applyRemove', { count })
              : t('admin.batch.apply', { count })}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/**
 * Picks contestants by pasting their usernames (or a CSV whose first column
 * names them), so a list from a spreadsheet becomes a selection in the
 * roster.
 */
export function SelectFromListDialog<P extends { username: string }>({
  open,
  onOpenChange,
  participants,
  onSelect,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Everyone enrolled. */
  participants: readonly P[];
  onSelect: (picked: P[]) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const [text, setText] = useState('');
  useEffect(() => {
    if (open) setText('');
  }, [open]);

  const names = parseUsernameList(text);
  const byName = new Map(
    participants.map((p) => [p.username.toLowerCase(), p]),
  );
  const picked = names.flatMap((n) => byName.get(n.toLowerCase()) ?? []);
  const missing = names.filter((n) => !byName.has(n.toLowerCase()));

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>{t('admin.batch.selectFromList')}</DialogTitle>
        </DialogHeader>
        <div className="space-y-1.5">
          <Label htmlFor="batch-list">{t('admin.batch.listLabel')}</Label>
          <Textarea
            id="batch-list"
            rows={8}
            value={text}
            placeholder={t('admin.batch.listPlaceholder')}
            onChange={(e) => setText(e.target.value)}
          />
          {names.length > 0 && (
            <p className="text-xs text-muted-foreground">
              {t('admin.batch.listMatched', {
                count: picked.length,
                total: names.length,
              })}
            </p>
          )}
          {missing.length > 0 && (
            <p className="max-h-24 overflow-y-auto break-words text-xs text-muted-foreground">
              {t('admin.batch.listMissing', {
                names: format.list(missing.slice(0, 20)),
                count: missing.length,
              })}
            </p>
          )}
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)}>
            {t('common.cancel')}
          </Button>
          <Button
            disabled={
              picked.length === 0 ||
              names.length > API_LIMITS.participantBatchMax
            }
            onClick={() => {
              onSelect(picked);
              onOpenChange(false);
            }}
          >
            {t('admin.batch.selectCount', { count: picked.length })}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

async function fetchBatches(
  apiClient: ApiClient,
  contestId: number,
  params: { page: number; per_page: number },
) {
  const { data, error } = await apiClient.GET(
    '/contests/{id}/participants/batches',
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

/** What one batch did, in words. */
function useDescribeBatch() {
  const { t } = useTranslation();
  return (batch: BatchSummary) => {
    const action = batch.action;
    if (!action) return t('admin.batch.log.undo', { id: batch.undoes ?? 0 });
    switch (action.kind) {
      case 'enroll':
        return t('admin.batch.action.enroll');
      case 'unenroll':
        return t('admin.batch.action.unenroll');
      case 'set_seat':
        return t('admin.batch.log.setSeat', {
          room: action.room || '—',
          seat: action.seat || '—',
        });
      case 'move_room':
        return t('admin.batch.log.moveRoom', { room: action.room || '—' });
    }
  };
}

/** Every batch change made to the contest's contestants, newest first. */
export function BatchHistoryTab({
  contestId,
  participants,
}: {
  contestId: number;
  /** Everyone enrolled, to see where an undo puts its teams among them. */
  participants: readonly SeatedTeam[];
}) {
  const { t } = useTranslation();
  const describe = useDescribeBatch();
  const columns: DataTableColumn<BatchSummary>[] = [
    { accessorKey: 'id', header: '#', size: 60 },
    {
      accessorKey: 'created_at',
      header: t('admin.batch.log.when'),
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          <Timestamp value={row.original.created_at} />
        </span>
      ),
    },
    {
      id: 'what',
      header: t('admin.batch.log.what'),
      cell: ({ row }) => <span>{describe(row.original)}</span>,
    },
    {
      accessorKey: 'changed',
      header: t('admin.batch.log.changed'),
      cell: ({ row }) => (
        <span className="tabular-nums">{row.original.changed}</span>
      ),
    },
    {
      accessorKey: 'actor_username',
      header: t('admin.batch.log.by'),
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          {row.original.actor_username ?? '—'}
        </span>
      ),
    },
    {
      id: 'undo',
      header: '',
      cell: ({ row }) =>
        row.original.undone_by != null ? (
          <span className="text-xs text-muted-foreground">
            {t('admin.batch.log.undoneBy', { id: row.original.undone_by })}
          </span>
        ) : row.original.can_undo ? (
          <UndoBatchButton
            contestId={contestId}
            participants={participants}
            batchId={row.original.id}
          />
        ) : null,
    },
  ];
  return (
    <DataTable
      columns={columns}
      queryKey={['contest-participant-batches', contestId]}
      fetchFn={(api, params) => fetchBatches(api, contestId, params)}
      defaultPerPage={20}
      emptyMessage={t('admin.batch.log.empty')}
    />
  );
}
