import {
  type ApiClient,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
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
  PaginatedList,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
  Textarea,
  Timestamp,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { ArrowRight, Undo2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { toast } from 'sonner';

import {
  BATCH_ACTIONS,
  BATCH_MAX,
  batchAction,
  type BatchActionKind,
  type BatchKeptReason,
  type BatchResult,
  type BatchSummary,
  type BatchTargets,
  parseUsernameList,
  type Placement,
} from '@/features/admin/participant-batch';

/** Who a batch reaches when it is opened from the roster's selection. */
export type BatchPreset =
  | { by: 'user_ids'; user_ids: number[] }
  | { by: 'search'; search: string; count: number };

/** How a batch opened from the toolbar picks its contestants. */
type FreeTargets = 'list' | 'search';

const PAGE = 50;

async function runBatch(
  apiClient: ApiClient,
  contestId: number,
  targets: BatchTargets,
  kind: BatchActionKind,
  room: string,
  seat: string,
  dryRun: boolean,
) {
  return apiClient.POST('/contests/{id}/participants/batch', {
    params: { path: { id: contestId } },
    body: {
      targets,
      action: batchAction(kind, room, seat),
      dry_run: dryRun,
    },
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
  const queryClient = useQueryClient();
  return () => {
    void queryClient.invalidateQueries({
      queryKey: ['contest-participants', contestId],
    });
    void queryClient.invalidateQueries({
      queryKey: ['contest-participant-batches', contestId],
    });
  };
}

/** "Hall B · B12", or what to say when they sit nowhere or are not enrolled. */
function placementLabel(
  p: Placement | null | undefined,
  labels: { notEnrolled: string; noSeat: string },
) {
  if (!p) return labels.notEnrolled;
  if (p.room && p.seat) return `${p.room} · ${p.seat}`;
  return p.room || p.seat || labels.noSeat;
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
  return (
    <div className="grid grid-cols-2 divide-x divide-y rounded-md border sm:grid-cols-4 sm:divide-y-0">
      {cells.map(([label, value]) => (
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
        <div className="overflow-hidden rounded-md border">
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
                              {placementLabel(c.before, labels)}
                            </span>
                            <ArrowRight
                              aria-hidden
                              className="h-3.5 w-3.5 text-muted-foreground"
                            />
                            <span>{placementLabel(c.after, labels)}</span>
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
        <div className="overflow-hidden rounded-md border">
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
 * Undoes batch `batchId`: previews the undo, asks, and applies it. Shown
 * after a batch is applied and on every batch in the history.
 */
function UndoBatchButton({
  contestId,
  batchId,
  onUndone,
}: {
  contestId: number;
  batchId: number;
  onUndone?: () => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const errorMessage = useErrorMessage();
  const refresh = useRefreshRoster(contestId);
  const [preview, setPreview] = useState<BatchResult | null>(null);
  const [busy, setBusy] = useState(false);

  async function open() {
    setBusy(true);
    const { data, error } = await undoBatch(
      apiClient,
      contestId,
      batchId,
      true,
    );
    setBusy(false);
    if (error || !data) {
      toast.error(errorMessage(error, t('admin.batch.undoError')));
      return;
    }
    setPreview(data);
  }

  async function apply() {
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
    setPreview(null);
    refresh();
    onUndone?.();
  }

  return (
    <>
      <Button
        size="sm"
        variant="outline"
        disabled={busy}
        onClick={() => void open()}
      >
        <Undo2 className="mr-1.5 h-3.5 w-3.5" />
        {t('admin.batch.undo')}
      </Button>
      <Dialog
        open={preview !== null}
        onOpenChange={(next) => {
          if (!next) setPreview(null);
        }}
      >
        <DialogContent className="flex max-h-[90vh] max-w-3xl flex-col">
          <DialogHeader>
            <DialogTitle>{t('admin.batch.undoTitle')}</DialogTitle>
          </DialogHeader>
          <div className="min-h-0 flex-1 overflow-y-auto">
            {preview && <BatchOutcome result={preview} />}
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setPreview(null)}>
              {t('common.cancel')}
            </Button>
            <Button disabled={busy} onClick={() => void apply()}>
              {t('admin.batch.undoConfirm', {
                count: preview?.changes.length ?? 0,
              })}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}

/**
 * One change to many contestants: enrol, remove, seat or move them. It
 * previews first and is applied only from the preview; once applied it can
 * be undone here or from the history.
 */
export function BatchChangeDialog({
  contestId,
  open,
  onOpenChange,
  preset,
  onApplied,
}: {
  contestId: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The roster's selection, or `null` to name contestants here. */
  preset: BatchPreset | null;
  onApplied?: () => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const errorMessage = useErrorMessage();
  const refresh = useRefreshRoster(contestId);
  const [confirm, confirmDialog] = useConfirmDialog();
  const [kind, setKind] = useState<BatchActionKind>(
    preset ? 'set_seat' : 'enroll',
  );
  const [who, setWho] = useState<FreeTargets>('list');
  const [list, setList] = useState('');
  const [search, setSearch] = useState('');
  const [room, setRoom] = useState('');
  const [seat, setSeat] = useState('');
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState('');
  const [result, setResult] = useState<BatchResult | null>(null);

  useEffect(() => {
    if (!open) return;
    setKind(preset ? 'set_seat' : 'enroll');
    setWho('list');
    setList('');
    setSearch('');
    setRoom('');
    setSeat('');
    setErrorMsg('');
    setResult(null);
  }, [open, preset]);

  const pasted = parseUsernameList(list);
  const targets: BatchTargets | null = preset
    ? preset
    : who === 'list'
      ? pasted.length > 0
        ? { by: 'usernames', usernames: pasted }
        : null
      : kind === 'enroll' && !search.trim()
        ? null
        : { by: 'search', search };
  const tooMany = !preset && who === 'list' && pasted.length > BATCH_MAX;

  const clearResult = () => {
    setResult(null);
    setErrorMsg('');
  };

  async function send(dryRun: boolean) {
    if (!targets) return;
    setBusy(true);
    setErrorMsg('');
    const { data, error } = await runBatch(
      apiClient,
      contestId,
      targets,
      kind,
      room,
      seat,
      dryRun,
    );
    setBusy(false);
    if (error || !data) {
      setErrorMsg(errorMessage(error, t('admin.batch.error')));
      return;
    }
    setResult(data);
    if (!dryRun) {
      toast.success(t('admin.batch.applied', { count: data.changes.length }));
      refresh();
      onApplied?.();
    }
  }

  function apply() {
    if (!result) return;
    if (kind === 'unenroll') {
      confirm({
        title: t('admin.batch.unenrollConfirm', {
          count: result.changes.length,
        }),
        description: t('admin.batch.unenrollConfirmDesc'),
        confirmLabel: t('admin.batch.action.unenroll'),
        destructive: true,
        onConfirm: () => send(false),
      });
      return;
    }
    void send(false);
  }

  const scope = preset
    ? preset.by === 'user_ids'
      ? t('admin.batch.scope.picked', { count: preset.user_ids.length })
      : t('admin.batch.scope.matching', { count: preset.count })
    : null;
  const applied = result?.applied ?? false;
  const actions = preset
    ? BATCH_ACTIONS.filter((a) => a !== 'enroll')
    : BATCH_ACTIONS;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex max-h-[90vh] max-w-3xl flex-col">
        <DialogHeader>
          <DialogTitle>{t('admin.batch.title')}</DialogTitle>
          {scope && <DialogDescription>{scope}</DialogDescription>}
        </DialogHeader>
        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-0.5">
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <Label htmlFor="batch-action">
                {t('admin.batch.actionLabel')}
              </Label>
              <Select
                value={kind}
                disabled={applied}
                onValueChange={(next) => {
                  setKind(next as BatchActionKind);
                  clearResult();
                }}
              >
                <SelectTrigger id="batch-action">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {actions.map((a) => (
                    <SelectItem key={a} value={a}>
                      {t(`admin.batch.action.${a}`)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            {!preset && (
              <div className="space-y-1.5">
                <Label htmlFor="batch-who">{t('admin.batch.whoLabel')}</Label>
                <Select
                  value={who}
                  disabled={applied}
                  onValueChange={(next) => {
                    setWho(next as FreeTargets);
                    clearResult();
                  }}
                >
                  <SelectTrigger id="batch-who">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="list">
                      {t('admin.batch.who.list')}
                    </SelectItem>
                    <SelectItem value="search">
                      {kind === 'enroll'
                        ? t('admin.batch.who.searchAccounts')
                        : t('admin.batch.who.searchEnrolled')}
                    </SelectItem>
                  </SelectContent>
                </Select>
              </div>
            )}
          </div>

          {!preset && who === 'list' && (
            <div className="space-y-1.5">
              <Label htmlFor="batch-list">{t('admin.batch.listLabel')}</Label>
              <Textarea
                id="batch-list"
                rows={6}
                value={list}
                disabled={applied}
                placeholder={t('admin.batch.listPlaceholder')}
                onChange={(e) => {
                  setList(e.target.value);
                  clearResult();
                }}
              />
              <p className="text-xs text-muted-foreground">
                {tooMany
                  ? t('admin.batch.tooMany', { max: BATCH_MAX })
                  : t('admin.batch.listCount', { count: pasted.length })}
              </p>
            </div>
          )}
          {!preset && who === 'search' && (
            <div className="space-y-1.5">
              <Label htmlFor="batch-search">
                {t('admin.batch.searchLabel')}
              </Label>
              <Input
                id="batch-search"
                value={search}
                disabled={applied}
                placeholder={
                  kind === 'enroll'
                    ? t('admin.batch.searchAccountsPlaceholder')
                    : t('admin.batch.searchEnrolledPlaceholder')
                }
                onChange={(e) => {
                  setSearch(e.target.value);
                  clearResult();
                }}
              />
            </div>
          )}

          {(kind === 'set_seat' || kind === 'move_room') && (
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="space-y-1.5">
                <Label htmlFor="batch-room">
                  {t('admin.participants.room')}
                </Label>
                <Input
                  id="batch-room"
                  value={room}
                  maxLength={64}
                  disabled={applied}
                  onChange={(e) => {
                    setRoom(e.target.value);
                    clearResult();
                  }}
                />
              </div>
              {kind === 'set_seat' && (
                <div className="space-y-1.5">
                  <Label htmlFor="batch-seat">
                    {t('admin.participants.seat')}
                  </Label>
                  <Input
                    id="batch-seat"
                    value={seat}
                    maxLength={64}
                    disabled={applied}
                    onChange={(e) => {
                      setSeat(e.target.value);
                      clearResult();
                    }}
                  />
                </div>
              )}
              <p className="text-xs text-muted-foreground sm:col-span-2">
                {kind === 'set_seat'
                  ? t('admin.batch.hint.set_seat')
                  : t('admin.batch.hint.move_room')}
              </p>
            </div>
          )}
          {kind === 'unenroll' && (
            <p className="text-xs text-muted-foreground">
              {t('admin.batch.hint.unenroll')}
            </p>
          )}

          {errorMsg && (
            <div className="rounded-md border border-destructive/20 bg-destructive/10 px-4 py-3 text-sm text-destructive">
              {errorMsg}
            </div>
          )}
          {result && <BatchOutcome result={result} />}
        </div>
        <DialogFooter className="gap-2">
          {applied && result?.batch_id != null ? (
            <UndoBatchButton
              contestId={contestId}
              batchId={result.batch_id}
              onUndone={() => onOpenChange(false)}
            />
          ) : null}
          {applied ? (
            <Button onClick={() => onOpenChange(false)}>
              {t('admin.batch.done')}
            </Button>
          ) : result ? (
            <Button
              disabled={busy || result.changes.length === 0}
              variant={kind === 'unenroll' ? 'destructive' : 'default'}
              onClick={apply}
            >
              {t('admin.batch.apply', { count: result.changes.length })}
            </Button>
          ) : (
            <Button
              disabled={busy || !targets || tooMany}
              onClick={() => void send(true)}
            >
              {t('admin.batch.preview')}
            </Button>
          )}
        </DialogFooter>
        {confirmDialog}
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
export function BatchHistoryTab({ contestId }: { contestId: number }) {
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
          <UndoBatchButton contestId={contestId} batchId={row.original.id} />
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
