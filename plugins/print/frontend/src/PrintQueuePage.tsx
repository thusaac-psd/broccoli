import {
  type IdempotentResult,
  TranslatedError,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import {
  unsettledMessageKey,
  useAsyncSubmit,
  useSelection,
} from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_ASSIST, CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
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
  FilterDropdown,
  PageLayout,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Textarea,
  toast,
  useConfirmDialog,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import {
  AlertTriangle,
  Ban,
  CheckCircle2,
  CircleDot,
  Code2,
  Crosshair,
  MapPin,
  Printer,
  RotateCcw,
} from 'lucide-react';
import { useCallback, useMemo, useRef, useState } from 'react';
import { useParams } from 'react-router';

import { PrinterBoard } from './components/PrinterBoard';
import { StationsPanel } from './components/StationsPanel';
import { StatusPill } from './components/StatusPill';
import { usePrintApi } from './hooks/usePrintApi';
import { useStations } from './hooks/useStations';
import { ALL_STATUSES, formatRelative } from './lib/format';
import { JOBS_POLL } from './lib/live';
import type { BoardPrinter } from './lib/printers';
import type { PrintJob, PrintStatus, StaffMove } from './types';

const ANY = 'any';

const PER_PAGE = 25;

export function PrintQueuePage() {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const format = useFormat();
  const { user } = useAuth();
  const api = usePrintApi();
  const contestId = Number(useParams().contestId);
  // Runners work the queue; approving a job and reading its source are the
  // organizers'.
  const canManage = user?.permissions.includes(CONTEST_MANAGE) ?? false;

  const [statusFilter, setStatusFilter] = useState<PrintStatus | ''>('');
  const [stationFilter, setStationFilter] = useState('');
  const [printerFilter, setPrinterFilter] = useState('');
  const [search, setSearch] = useState('');
  // Picked jobs, kept across pages and dropped when the filters or search
  // change, so a batch action never reaches a job the queue no longer shows.
  const [selected, setSelected] = useSelection<number>([
    statusFilter,
    stationFilter,
    printerFilter,
    search,
  ]);
  const [confirm, confirmDialog] = useConfirmDialog();
  const batchSubmit = useAsyncSubmit();
  const [approving, setApproving] = useState(false);
  const [batchConfirm, setBatchConfirm] = useState<{
    type: 'reprint' | 'cancel' | 'pin';
    count: number;
    fn: (printer?: string | null) => Promise<void>;
  } | null>(null);
  const [pinPrinter, setPinPrinter] = useState<string>('');
  const [codeViewJob, setCodeViewJob] = useState<PrintJob | null>(null);
  const [codeSource, setCodeSource] = useState<string | null>(null);

  // The station and printer names the filter dropdowns offer. The stations
  // tab polls the same query and says when its refreshes fail.
  const { data: stationsResp, isSuccess: stationsLoaded } =
    useStations(contestId);
  const stations = stationsLoaded ? stationsResp.data : [];
  const stationNames = stations.map((s) => s.name);
  const printerNames = [
    ...new Set(
      stations.flatMap((s) =>
        (Array.isArray(s.printers) ? s.printers : []).map((p) => p.name),
      ),
    ),
  ];

  const queryClient = useQueryClient();
  const refresh = useCallback(() => {
    void queryClient.invalidateQueries({ queryKey: ['print', 'jobs'] });
    void queryClient.invalidateQueries({ queryKey: ['print', 'stations'] });
    setSelected(new Set());
  }, [queryClient]);

  // Runs job actions in order and refreshes the queue. Rejects with the
  // message to show when one fails or its outcome is unknown (it may have
  // happened: the refreshed queue shows whether it did), stopping there.
  const act = useCallback(
    async (actions: (() => Promise<IdempotentResult<unknown>>)[]) => {
      try {
        for (const action of actions) {
          const result = await action().catch((error: unknown) => {
            throw new TranslatedError(
              errorMessage(error, t('print.action.failed')),
            );
          });
          if (!result.settled) {
            throw new TranslatedError(t(unsettledMessageKey(result.outcome)));
          }
        }
      } finally {
        refresh();
      }
    },
    [errorMessage, refresh, t],
  );

  // An action outside a confirm dialog reports its failure as a toast.
  const actNow = useCallback(
    (action: () => Promise<IdempotentResult<unknown>>) =>
      act([action]).catch((error: unknown) =>
        toast.error(errorMessage(error, t('print.action.failed'))),
      ),
    [act, errorMessage, t],
  );

  // Sends the jobs a stalled printer holds back to the queue, where the
  // other printers take them.
  const [requeueing, setRequeueing] = useState<string | null>(null);
  const requeue = useCallback(
    async (printer: BoardPrinter) => {
      setRequeueing(`${printer.station}/${printer.name}`);
      try {
        const held = await Promise.all(
          (['claimed', 'printing'] as const).map((status) =>
            api.adminListJobs({
              page: 1,
              per_page: 200,
              contest_id: String(contestId),
              station: printer.station,
              printer: printer.name,
              status,
            }),
          ),
        );
        const ids = held
          .flatMap((page) => page.data)
          .filter((job) => job.actions.includes('reprint'))
          .map((job) => job.id);
        if (ids.length === 0) {
          toast.info(t('print.board.requeueNone', { printer: printer.name }));
          return;
        }
        await act(ids.map((id) => () => api.reprintJob(id)));
        toast.success(t('print.board.requeued', { count: ids.length }));
      } catch (error: unknown) {
        toast.error(errorMessage(error, t('print.action.failed')));
      } finally {
        setRequeueing(null);
      }
    },
    [act, api, contestId, errorMessage, t],
  );

  const handleViewCode = useCallback(
    async (job: PrintJob) => {
      setCodeViewJob(job);
      setCodeSource(null);
      try {
        const r = await api.getJob(job.id);
        setCodeSource(r.data.source);
      } catch (error: unknown) {
        // A source that could not be read is never shown as if it were the
        // code: the viewer closes and says so.
        setCodeViewJob(null);
        toast.error(errorMessage(error, t('print.queue.codeLoadFailed')));
      }
    },
    [api, errorMessage, t],
  );

  // The moves each listed job allowed when last fetched. A batch action goes
  // only to the picked jobs that allow it, so a mixed pick never stops on a
  // job in the wrong state.
  const movesOf = useRef(new Map<number, StaffMove[]>());
  const pickedFor = useCallback(
    (move: StaffMove) =>
      [...selected].filter((id) => movesOf.current.get(id)?.includes(move)),
    [selected],
  );
  const batchAct = useCallback(
    (
      move: StaffMove,
      action: (id: number) => Promise<IdempotentResult<unknown>>,
    ) => act(pickedFor(move).map((id) => () => action(id))),
    [pickedFor, act],
  );

  const fetchJobs = useCallback(
    (
      _api: unknown,
      params: {
        page: number;
        per_page: number;
        search?: string;
        sort_by?: string;
        sort_order?: 'asc' | 'desc';
      },
    ) =>
      api
        .adminListJobs({
          ...params,
          status: statusFilter || undefined,
          contest_id: String(contestId),
          station: stationFilter || undefined,
          printer: printerFilter || undefined,
        })
        .then((resp) => {
          for (const job of resp.data) {
            movesOf.current.set(
              job.id,
              job.actions.filter((m) => canManage || m !== 'approve'),
            );
          }
          return resp;
        }),
    [api, contestId, canManage, statusFilter, stationFilter, printerFilter],
  );

  const columns = useMemo<DataTableColumn<PrintJob>[]>(
    () => [
      {
        id: 'id',
        header: t('print.queue.col.id'),
        cell: ({ row }) => (
          <span className="font-mono text-xs text-muted-foreground">
            #{row.original.id}
          </span>
        ),
      },
      {
        id: 'who',
        header: t('print.queue.col.who'),
        cell: ({ row }) => {
          const { seat, room } = row.original;
          return (
            <div className="flex min-w-36 max-w-52 flex-col">
              <span
                className="truncate font-medium text-foreground"
                title={row.original.display_name || row.original.username}
              >
                {row.original.display_name || row.original.username}
              </span>
              {(seat || room) && (
                <span className="text-xs text-muted-foreground">
                  {seat && (
                    <span className="font-semibold tabular-nums text-foreground">
                      {seat}
                    </span>
                  )}
                  {seat && room && ' \u00b7 '}
                  {room}
                </span>
              )}
            </div>
          );
        },
      },
      {
        id: 'problem',
        header: t('print.queue.col.problem'),
        cell: ({ row }) =>
          row.original.problem_label ? (
            <span className="inline-flex h-6 min-w-6 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold text-foreground">
              {row.original.problem_label}
            </span>
          ) : (
            <span className="text-muted-foreground">—</span>
          ),
      },
      {
        id: 'file',
        header: t('print.queue.col.file'),
        cell: ({ row }) => (
          <div className="flex flex-col">
            <code
              className="max-w-44 truncate font-mono text-xs text-foreground 2xl:max-w-xs"
              title={row.original.filename}
            >
              {row.original.filename}
            </code>
            <span className="text-xs text-muted-foreground">
              {row.original.language}
            </span>
          </div>
        ),
      },
      {
        id: 'pages',
        header: t('print.queue.col.pages'),
        cell: ({ row }) => (
          <span className="tabular-nums text-xs text-muted-foreground">
            {row.original.pages ?? row.original.pages_est ?? '—'}
          </span>
        ),
      },
      {
        id: 'status',
        header: t('print.queue.col.status'),
        cell: ({ row }) => <StatusPill status={row.original.status} />,
      },
      {
        id: 'station',
        header: t('print.queue.col.station'),
        cell: ({ row }) =>
          row.original.claimed_by ? (
            <div className="flex max-w-40 flex-col text-xs">
              {row.original.claimed_printer && (
                <span
                  className="truncate text-foreground"
                  title={row.original.claimed_printer}
                >
                  {row.original.claimed_printer}
                </span>
              )}
              <span
                className="truncate text-muted-foreground"
                title={row.original.claimed_by}
              >
                {row.original.claimed_by}
              </span>
            </div>
          ) : (
            <span className="text-muted-foreground">—</span>
          ),
      },
      {
        id: 'created_at',
        accessorKey: 'created_at',
        sortKey: 'created_at',
        header: t('print.queue.col.created'),
        cell: ({ row }) => (
          <span className="whitespace-nowrap text-xs text-muted-foreground tabular-nums">
            {formatRelative(format, row.original.created_at)}
          </span>
        ),
      },
      {
        id: 'actions',
        pinEnd: true,
        header: '',
        cell: ({ row }) => {
          const job = row.original;
          return (
            <div className="flex items-center justify-end gap-1">
              {canManage && (
                <WithTooltip content={t('print.queue.action.viewCode')}>
                  <Button
                    aria-label={t('print.queue.action.viewCode')}
                    variant="ghost"
                    size="sm"
                    className="h-7 gap-1 text-muted-foreground hover:text-foreground"
                    onClick={() => handleViewCode(job)}
                    title={t('print.queue.action.viewCode')}
                  >
                    <Code2 className="h-4 w-4" />
                  </Button>
                </WithTooltip>
              )}
              {canManage && job.actions.includes('approve') && (
                <WithTooltip content={t('print.queue.action.approve')}>
                  <Button
                    aria-label={t('print.queue.action.approve')}
                    variant="ghost"
                    size="sm"
                    className="h-7 gap-1 text-emerald-600 hover:text-emerald-700 dark:text-emerald-400"
                    onClick={() => actNow(() => api.approveJob(job.id))}
                    title={t('print.queue.action.approve')}
                  >
                    <CheckCircle2 className="h-4 w-4" />
                  </Button>
                </WithTooltip>
              )}
              {job.actions.includes('reprint') && (
                <WithTooltip content={t('print.queue.action.reprint')}>
                  <Button
                    aria-label={t('print.queue.action.reprint')}
                    variant="ghost"
                    size="sm"
                    className="h-7 gap-1 text-muted-foreground hover:text-foreground"
                    onClick={() =>
                      // Nothing of a failed job is on paper, so it goes
                      // straight back; any other may print a second copy.
                      job.status === 'failed'
                        ? void actNow(() => api.reprintJob(job.id))
                        : confirm({
                            title: t('print.queue.action.reprint'),
                            description: t(
                              job.status === 'printing'
                                ? 'print.queue.action.confirmReprintPrinting'
                                : 'print.queue.action.confirmReprint',
                              {
                                id: String(job.id),
                                who: job.display_name || job.username,
                              },
                            ),
                            confirmLabel: t('print.queue.action.reprint'),
                            onConfirm: () =>
                              act([() => api.reprintJob(job.id)]),
                          })
                    }
                    title={t('print.queue.action.reprint')}
                  >
                    <RotateCcw className="h-4 w-4" />
                  </Button>
                </WithTooltip>
              )}
              {job.actions.includes('cancel') && (
                <WithTooltip content={t('print.queue.action.cancel')}>
                  <Button
                    aria-label={t('print.queue.action.cancel')}
                    variant="ghost"
                    size="sm"
                    className="h-7 gap-1 text-muted-foreground hover:text-red-600 dark:hover:text-red-400"
                    onClick={() =>
                      confirm({
                        title: t('print.queue.action.cancel'),
                        description: t('print.queue.action.confirmCancel', {
                          id: String(job.id),
                          who: job.display_name || job.username,
                        }),
                        confirmLabel: t('print.queue.action.cancel'),
                        destructive: true,
                        onConfirm: () => act([() => api.cancelJob(job.id)]),
                      })
                    }
                    title={t('print.queue.action.cancel')}
                  >
                    <Ban className="h-4 w-4" />
                  </Button>
                </WithTooltip>
              )}
              {printerNames.length > 0 && job.actions.includes('pin') && (
                <Select
                  value=""
                  onValueChange={(v) =>
                    actNow(() =>
                      api.pinJob(job.id, v === '__clear__' ? null : v),
                    )
                  }
                >
                  <SelectTrigger
                    className="h-7 w-7 px-0"
                    aria-label={t('print.queue.action.pin')}
                    title={t('print.queue.action.pin')}
                  >
                    <Crosshair className="h-3.5 w-3.5" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="__clear__">
                      {t('print.queue.action.clearPin')}
                    </SelectItem>
                    {printerNames.map((p) => (
                      <SelectItem key={p} value={p}>
                        {p}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            </div>
          );
        },
      },
    ],
    [
      t,
      format,
      api,
      act,
      actNow,
      confirm,
      handleViewCode,
      printerNames,
      canManage,
    ],
  );

  const filterOptions = (
    all: string,
    options: { value: string; label: string }[],
  ) => [{ value: ANY, label: all }, ...options];

  const bulk = {
    approve: pickedFor('approve').length,
    reprint: pickedFor('reprint').length,
    cancel: pickedFor('cancel').length,
    pin: pickedFor('pin').length,
  };

  const toolbar = (
    <>
      <FilterDropdown
        icon={<CircleDot className="h-4 w-4" />}
        value={statusFilter || ANY}
        options={filterOptions(
          t('print.queue.filter.anyStatus'),
          ALL_STATUSES.map((s) => ({
            value: s,
            label: t(`print.status.${s}`),
          })),
        )}
        onChange={(v) =>
          setStatusFilter(ALL_STATUSES.find((s) => s === v) ?? '')
        }
      />
      {stationNames.length > 0 && (
        <FilterDropdown
          icon={<MapPin className="h-4 w-4" />}
          value={stationFilter || ANY}
          options={filterOptions(
            t('print.queue.filter.anyStation'),
            stationNames.map((s) => ({ value: s, label: s })),
          )}
          onChange={(v) => setStationFilter(v === ANY ? '' : v)}
        />
      )}
      {printerNames.length > 0 && (
        <FilterDropdown
          icon={<Printer className="h-4 w-4" />}
          value={printerFilter || ANY}
          options={filterOptions(
            t('print.queue.filter.anyPrinter'),
            printerNames.map((p) => ({ value: p, label: p })),
          )}
          onChange={(v) => setPrinterFilter(v === ANY ? '' : v)}
        />
      )}
    </>
  );

  const bulkActions = (
    <>
      {bulk.approve > 0 && (
        <Button
          variant="outline"
          size="sm"
          disabled={approving}
          onClick={() => {
            setApproving(true);
            batchAct('approve', (id) => api.approveJob(id))
              .catch((error: unknown) =>
                toast.error(errorMessage(error, t('print.action.failed'))),
              )
              .finally(() => setApproving(false));
          }}
        >
          <CheckCircle2 className="h-4 w-4" />
          {t('print.queue.action.approve')}
        </Button>
      )}
      {bulk.reprint > 0 && (
        <Button
          variant="outline"
          size="sm"
          onClick={() =>
            setBatchConfirm({
              type: 'reprint',
              count: bulk.reprint,
              fn: () => batchAct('reprint', (id) => api.reprintJob(id)),
            })
          }
        >
          <RotateCcw className="h-4 w-4" />
          {t('print.queue.action.reprint')}
        </Button>
      )}
      {printerNames.length > 0 && bulk.pin > 0 && (
        <Button
          variant="outline"
          size="sm"
          onClick={() =>
            setBatchConfirm({
              type: 'pin',
              count: bulk.pin,
              fn: (printer) =>
                batchAct('pin', (id) => api.pinJob(id, printer ?? null)),
            })
          }
        >
          <Crosshair className="h-4 w-4" />
          {t('print.queue.action.pin')}
        </Button>
      )}
      {bulk.cancel > 0 && (
        <Button
          variant="destructive"
          size="sm"
          onClick={() =>
            setBatchConfirm({
              type: 'cancel',
              count: bulk.cancel,
              fn: () => batchAct('cancel', (id) => api.cancelJob(id)),
            })
          }
        >
          <Ban className="h-4 w-4" />
          {t('print.queue.action.cancel')}
        </Button>
      )}
    </>
  );

  if (!user?.permissions.includes(CONTEST_ASSIST)) {
    return (
      <div className="flex h-[60vh] items-center justify-center p-6">
        <p className="text-sm text-muted-foreground">
          {t('print.queue.staffOnly')}
        </p>
      </div>
    );
  }

  return (
    <PageLayout pageId="print-queue" title={t('print.queue.title')}>
      <Tabs defaultValue="jobs">
        <TabsList>
          <TabsTrigger value="jobs">{t('print.queue.tab.jobs')}</TabsTrigger>
          <TabsTrigger value="stations">
            {t('print.queue.tab.stations')}
          </TabsTrigger>
        </TabsList>

        <TabsContent value="jobs" className="flex flex-col gap-4">
          {stationsLoaded && (
            <PrinterBoard
              stations={stationsResp}
              activePrinter={printerFilter}
              onPickPrinter={setPrinterFilter}
              onRequeue={(printer) => void requeue(printer)}
              requeueing={requeueing}
            />
          )}
          <DataTable<PrintJob>
            columns={columns}
            queryKey={[
              'print',
              'jobs',
              contestId,
              statusFilter || 'all',
              stationFilter,
              printerFilter,
            ]}
            poll={JOBS_POLL}
            fetchFn={fetchJobs}
            searchable
            onSearchChange={setSearch}
            searchPlaceholder={t('print.queue.search')}
            defaultPerPage={PER_PAGE}
            defaultSortBy="created_at"
            defaultSortOrder="desc"
            emptyMessage={t('print.queue.empty')}
            toolbar={toolbar}
            filtersActive={!!(statusFilter || stationFilter || printerFilter)}
            onClearFilters={() => {
              setStatusFilter('');
              setStationFilter('');
              setPrinterFilter('');
            }}
            selection={{
              getRowId: (row) => row.id,
              selected,
              onSelectedChange: (next) => setSelected(next as Set<number>),
            }}
            rowLabel={(row) => t('print.queue.jobLabel', { id: row.id })}
            bulkActions={bulkActions}
          />
        </TabsContent>

        <TabsContent value="stations">
          <StationsPanel contestId={contestId} />
        </TabsContent>
      </Tabs>

      {/* Batch reprint, cancel, and pin share this dialog */}
      <Dialog
        open={!!batchConfirm}
        onOpenChange={(o) => {
          if (!o && !batchSubmit.submitting) {
            batchSubmit.reset();
            setBatchConfirm(null);
            setPinPrinter('');
          }
        }}
      >
        <DialogContent className="sm:max-w-sm">
          <DialogHeader>
            <DialogTitle className="flex items-center gap-2">
              {batchConfirm?.type === 'cancel' ? (
                <AlertTriangle className="h-5 w-5 text-destructive" />
              ) : batchConfirm?.type === 'pin' ? (
                <Crosshair className="h-5 w-5" />
              ) : (
                <RotateCcw className="h-5 w-5" />
              )}
              {batchConfirm?.type === 'cancel'
                ? t('print.queue.action.cancel')
                : batchConfirm?.type === 'pin'
                  ? t('print.queue.action.pin')
                  : t('print.queue.action.reprint')}
            </DialogTitle>
            <DialogDescription>
              {batchConfirm?.type === 'cancel'
                ? t('print.queue.action.confirmCancelBatch', {
                    count: batchConfirm?.count ?? 0,
                  })
                : batchConfirm?.type === 'pin'
                  ? t('print.queue.action.confirmPinBatch', {
                      count: batchConfirm?.count ?? 0,
                    })
                  : t('print.queue.action.confirmReprintBatch', {
                      count: batchConfirm?.count ?? 0,
                    })}
            </DialogDescription>
          </DialogHeader>
          {batchConfirm?.type === 'pin' && printerNames.length > 0 && (
            <Select value={pinPrinter} onValueChange={setPinPrinter}>
              <SelectTrigger
                aria-label={t('print.queue.action.pinPlaceholder')}
                className="h-8 text-sm"
              >
                <SelectValue
                  placeholder={t('print.queue.action.pinPlaceholder')}
                />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="__clear__">
                  {t('print.queue.action.clearPin')}
                </SelectItem>
                {printerNames.map((p) => (
                  <SelectItem key={p} value={p}>
                    {p}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
          {batchSubmit.state.status === 'failed' && (
            <p role="alert" className="text-sm text-destructive">
              {errorMessage(batchSubmit.state.error, t('print.action.failed'))}
            </p>
          )}
          <DialogFooter>
            <Button
              variant="ghost"
              disabled={batchSubmit.submitting}
              onClick={() => {
                batchSubmit.reset();
                setBatchConfirm(null);
                setPinPrinter('');
              }}
            >
              {t('print.dialog.cancel')}
            </Button>
            <Button
              variant={
                batchConfirm?.type === 'cancel' ? 'destructive' : 'default'
              }
              disabled={
                batchSubmit.submitting ||
                (batchConfirm?.type === 'pin' && !pinPrinter)
              }
              onClick={async () => {
                if (!batchConfirm) return;
                const printer =
                  batchConfirm.type === 'pin'
                    ? pinPrinter === '__clear__'
                      ? null
                      : pinPrinter
                    : undefined;
                if (await batchSubmit.submit(() => batchConfirm.fn(printer))) {
                  setBatchConfirm(null);
                  setPinPrinter('');
                }
              }}
            >
              {batchConfirm?.type === 'cancel'
                ? t('print.queue.action.cancel')
                : batchConfirm?.type === 'pin'
                  ? t('print.queue.action.pin')
                  : t('print.queue.action.reprint')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {confirmDialog}

      {/* Code viewer */}
      <Dialog
        open={!!codeViewJob}
        onOpenChange={(o) => {
          if (!o) {
            setCodeViewJob(null);
            setCodeSource(null);
          }
        }}
      >
        <DialogContent className="sm:max-w-2xl">
          <DialogHeader>
            <DialogTitle className="flex items-center gap-2 font-mono text-sm">
              <Code2 className="h-4 w-4" />
              {codeViewJob
                ? t('print.queue.codeTitle', {
                    filename: codeViewJob.filename,
                    who: codeViewJob.display_name || codeViewJob.username,
                  })
                : ''}
            </DialogTitle>
            <DialogDescription>
              {codeViewJob?.language && (
                <span className="text-xs">{codeViewJob.language}</span>
              )}
            </DialogDescription>
          </DialogHeader>
          <Textarea
            aria-label={t('print.queue.action.viewCode')}
            className="h-96 resize-none font-mono text-xs leading-relaxed"
            value={codeSource ?? ''}
            placeholder={
              codeSource === null ? t('print.queue.codeLoading') : undefined
            }
            readOnly
            spellCheck={false}
          />
          <DialogFooter>
            <Button
              variant="ghost"
              onClick={() => {
                setCodeViewJob(null);
                setCodeSource(null);
              }}
            >
              {t('print.dialog.cancel')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </PageLayout>
  );
}
