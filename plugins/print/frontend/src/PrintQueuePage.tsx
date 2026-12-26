import {
  type IdempotentResult,
  TranslatedError,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import {
  unsettledMessageKey,
  useAsyncSubmit,
  useIsMobile,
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
import { useParams, useSearchParams } from 'react-router';

import { JobActions, type JobHandlers } from './components/JobActions';
import {
  JobAuthor,
  JobPrinter,
  JobSeat,
  JobStatus,
  ProblemLabel,
} from './components/JobCells';
import { PrinterBoard, UnservedRooms } from './components/PrinterBoard';
import { PrinterSelect } from './components/PrinterSelect';
import { StationsPanel } from './components/StationsPanel';
import { UnservedJobsList } from './components/UnservedJobsList';
import { usePrintApi } from './hooks/usePrintApi';
import { useRememberedRoom } from './hooks/useRememberedRoom';
import { useStations } from './hooks/useStations';
import { ALL_STATUSES, formatRelative } from './lib/format';
import { JOBS_POLL } from './lib/live';
import {
  type BoardPrinter,
  type PrinterChoice,
  printerChoices,
  printerKey,
} from './lib/printers';
import type {
  PrinterRef,
  PrintJob,
  PrintStatus,
  StaffMove,
  UnservedJobs,
} from './types';

const ANY = 'any';

const PER_PAGE = 25;

/** What a batch action needs to know of a picked job. */
interface PickedJob {
  moves: StaffMove[];
  mayBePrinted: boolean;
}

function printerRef(choice: PrinterChoice | null): PrinterRef | null {
  return choice && { station: choice.station, printer: choice.printer };
}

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

  // A link may open the queue on the jobs of one status (`printQueuePath`).
  const [searchParams] = useSearchParams();
  const [statusFilter, setStatusFilter] = useState<PrintStatus | ''>(
    () => ALL_STATUSES.find((s) => s === searchParams.get('status')) ?? '',
  );
  const [stationFilter, setStationFilter] = useState('');
  // A printer's key: two stations may have printers of one name.
  const [printerFilter, setPrinterFilter] = useState('');
  const [roomChoice, setRoom] = useRememberedRoom(contestId);
  const [search, setSearch] = useState('');
  // Picked jobs, kept across pages and dropped when the filters or search
  // change, so a batch action never reaches a job the queue no longer shows.
  const [selected, setSelected] = useSelection<number>([
    statusFilter,
    stationFilter,
    printerFilter,
    roomChoice,
    search,
  ]);
  const [confirm, confirmDialog] = useConfirmDialog();
  const batchSubmit = useAsyncSubmit({ silent: true });
  const [approving, setApproving] = useState(false);
  const [batchConfirm, setBatchConfirm] = useState<{
    type: 'reprint' | 'cancel' | 'pin';
    count: number;
    /** Of those, how many may have a copy on paper already. */
    mayBePrinted: number;
    fn: (target: PrinterRef | null) => Promise<void>;
  } | null>(null);
  /** The printer the batch goes to: null for any, unset until picked. */
  const [pinPrinter, setPinPrinter] = useState<PrinterChoice | null>();
  const [codeViewJob, setCodeViewJob] = useState<PrintJob | null>(null);
  const [codeSource, setCodeSource] = useState<string | null>(null);

  // The station and printer names the filter dropdowns offer. The stations
  // tab polls the same query and says when its refreshes fail.
  const { data: stationsResp, isSuccess: stationsLoaded } =
    useStations(contestId);
  const stations = stationsLoaded ? stationsResp.data : [];
  const stationNames = stations.map((s) => s.name);
  const printers = useMemo(
    () => printerChoices(stationsResp?.data ?? []),
    [stationsResp],
  );
  const printerPick = printers.find((p) => p.key === printerFilter);
  // The room filter shows where the contest has rooms to tell apart. A room
  // remembered from a seat plan that no longer has it filters nothing.
  const rooms = stationsLoaded ? stationsResp.rooms : [];
  const room = !stationsLoaded || rooms.includes(roomChoice) ? roomChoice : '';

  const queryClient = useQueryClient();
  const refresh = useCallback(() => {
    for (const read of ['jobs', 'stations', 'summary']) {
      void queryClient.invalidateQueries({ queryKey: ['print', read] });
    }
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
      setRequeueing(
        printerKey({ station: printer.station, printer: printer.name }),
      );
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

  // Sends the jobs no station would take to a printer that works.
  const [sending, setSending] = useState(false);
  const sendUnserved = useCallback(
    async (jobs: UnservedJobs, { station, printer, label }: PrinterChoice) => {
      setSending(true);
      try {
        await act(
          jobs.job_ids.map((id) => () => api.pinJob(id, { station, printer })),
        );
        toast.success(
          t('print.unserved.sent', {
            count: jobs.job_ids.length,
            printer: label,
          }),
        );
      } catch (error: unknown) {
        toast.error(errorMessage(error, t('print.action.failed')));
      } finally {
        setSending(false);
      }
    },
    [act, api, errorMessage, t],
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

  // What each listed job allowed when last fetched. A batch action goes only
  // to the picked jobs that allow it, so a mixed pick never stops on a job in
  // the wrong state.
  const listed = useRef(new Map<number, PickedJob>());
  const pickedFor = useCallback(
    (move: StaffMove) =>
      [...selected].filter((id) =>
        listed.current.get(id)?.moves.includes(move),
      ),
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
          station: printerPick?.station ?? (stationFilter || undefined),
          printer: printerPick?.printer,
          room: room || undefined,
        })
        .then((resp) => {
          for (const job of resp.data) {
            listed.current.set(job.id, {
              moves: job.actions.filter((m) => canManage || m !== 'approve'),
              mayBePrinted: job.may_be_printed,
            });
          }
          return resp;
        }),
    [api, contestId, canManage, statusFilter, stationFilter, printerPick, room],
  );

  const on = useMemo<JobHandlers>(() => {
    const params = (job: PrintJob) => ({
      id: String(job.id),
      who: job.display_name || job.username,
    });
    /** Asks first when another copy may be a second one. */
    const print = (
      job: PrintJob,
      title: string,
      action: () => Promise<IdempotentResult<unknown>>,
    ) =>
      job.may_be_printed
        ? confirm({
            title,
            description: t(
              job.status === 'done'
                ? 'print.queue.action.confirmReprint'
                : 'print.queue.action.confirmReprintPrinting',
              params(job),
            ),
            confirmLabel: title,
            onConfirm: () => act([action]),
          })
        : void actNow(action);
    return {
      viewCode: (job) => void handleViewCode(job),
      approve: (job) => void actNow(() => api.approveJob(job.id)),
      reprint: (job) =>
        print(job, t('print.queue.action.reprint'), () =>
          api.reprintJob(job.id),
        ),
      pin: (job, choice) =>
        print(job, t('print.queue.action.pin'), () =>
          api.pinJob(job.id, printerRef(choice)),
        ),
      cancel: (job) =>
        confirm({
          title: t('print.queue.action.cancel'),
          description: t('print.queue.action.confirmCancel', params(job)),
          confirmLabel: t('print.queue.action.cancel'),
          destructive: true,
          onConfirm: () => act([() => api.cancelJob(job.id)]),
        }),
    };
  }, [act, actNow, api, confirm, handleViewCode, t]);

  const isPhone = useIsMobile();
  const columns = useMemo<DataTableColumn<PrintJob>[]>(() => {
    const actions = (job: PrintJob) => (
      <JobActions job={job} canManage={canManage} choices={printers} on={on} />
    );
    const pages = (job: PrintJob) =>
      t('print.board.pages', { count: job.pages ?? job.pages_est ?? 0 });
    // A phone shows each job as one block, what a runner reads first on top:
    // columns would scroll the seat or the buttons off the screen.
    if (isPhone) {
      return [
        {
          id: 'job',
          size: 300,
          header: t('print.queue.tab.jobs'),
          cell: ({ row: { original: job } }) => (
            <div className="flex flex-col gap-1.5 py-1">
              <div className="flex items-baseline justify-between gap-2">
                <JobSeat job={job} />
                <span className="ml-auto shrink-0 text-xs text-muted-foreground tabular-nums">
                  {formatRelative(format, job.created_at)}
                </span>
              </div>
              <JobAuthor job={job} />
              <div className="flex min-w-0 items-center gap-2 text-xs text-muted-foreground">
                {job.problem_label && (
                  <ProblemLabel label={job.problem_label} />
                )}
                <code className="truncate font-mono text-foreground">
                  {job.filename}
                </code>
                <span className="shrink-0 tabular-nums">{pages(job)}</span>
              </div>
              {(job.claimed_by || job.target_station) && (
                <JobPrinter job={job} className="max-w-none flex-row gap-2" />
              )}
              <div className="flex items-center justify-between gap-2">
                <JobStatus job={job} className="min-w-0" />
                <div className="-mr-3 shrink-0">{actions(job)}</div>
              </div>
            </div>
          ),
        },
      ];
    }
    return [
      {
        id: 'created_at',
        accessorKey: 'created_at',
        sortKey: 'created_at',
        header: t('print.queue.col.created'),
        cell: ({ row }) => (
          <div className="flex flex-col whitespace-nowrap text-xs text-muted-foreground tabular-nums">
            <span>{formatRelative(format, row.original.created_at)}</span>
            <span className="font-mono">#{row.original.id}</span>
          </div>
        ),
      },
      {
        id: 'who',
        header: t('print.queue.col.who'),
        cell: ({ row }) => (
          <div className="flex min-w-36 max-w-52 flex-col">
            <JobAuthor job={row.original} />
            <JobSeat job={row.original} />
          </div>
        ),
      },
      {
        id: 'file',
        header: t('print.queue.col.file'),
        cell: ({ row: { original: job } }) => (
          <div className="flex items-center gap-2">
            {job.problem_label && <ProblemLabel label={job.problem_label} />}
            <div className="flex min-w-0 flex-col">
              <code
                className="max-w-36 truncate font-mono text-xs text-foreground 2xl:max-w-xs"
                title={job.filename}
              >
                {job.filename}
              </code>
              <span className="whitespace-nowrap text-xs text-muted-foreground tabular-nums">
                {job.language}
                {' \u00b7 '}
                {pages(job)}
              </span>
            </div>
          </div>
        ),
      },
      {
        id: 'status',
        header: t('print.queue.col.status'),
        cell: ({ row }) => (
          <JobStatus job={row.original} className="max-w-56" />
        ),
      },
      {
        id: 'station',
        header: t('print.queue.col.station'),
        cell: ({ row }) => <JobPrinter job={row.original} />,
      },
      {
        id: 'actions',
        pinEnd: true,
        header: '',
        cell: ({ row }) => actions(row.original),
      },
    ];
  }, [t, format, on, printers, canManage, isPhone]);

  const filterOptions = (
    all: string,
    options: { value: string; label: string }[],
  ) => [{ value: ANY, label: all }, ...options];

  // A printer belongs to one station, so picking it drops another station.
  const pickPrinter = (key: string) => {
    setPrinterFilter(key);
    setStationFilter('');
  };

  const mayBePrinted = (move: StaffMove) =>
    pickedFor(move).filter((id) => listed.current.get(id)?.mayBePrinted).length;

  const closeBatch = () => {
    batchSubmit.reset();
    setBatchConfirm(null);
    setPinPrinter(undefined);
  };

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
          onChange={(v) => {
            setStationFilter(v === ANY ? '' : v);
            if (printerPick && printerPick.station !== v) setPrinterFilter('');
          }}
        />
      )}
      {printers.length > 0 && (
        <FilterDropdown
          icon={<Printer className="h-4 w-4" />}
          value={printerFilter || ANY}
          options={filterOptions(
            t('print.queue.filter.anyPrinter'),
            printers.map((p) => ({ value: p.key, label: p.label })),
          )}
          onChange={(v) => pickPrinter(v === ANY ? '' : v)}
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
              mayBePrinted: mayBePrinted('reprint'),
              fn: () => batchAct('reprint', (id) => api.reprintJob(id)),
            })
          }
        >
          <RotateCcw className="h-4 w-4" />
          {t('print.queue.action.reprint')}
        </Button>
      )}
      {printers.length > 0 && bulk.pin > 0 && (
        <Button
          variant="outline"
          size="sm"
          onClick={() =>
            setBatchConfirm({
              type: 'pin',
              count: bulk.pin,
              mayBePrinted: mayBePrinted('pin'),
              fn: (target) => batchAct('pin', (id) => api.pinJob(id, target)),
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
              mayBePrinted: 0,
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
              onPickPrinter={pickPrinter}
              onRequeue={(printer) => void requeue(printer)}
              requeueing={requeueing}
            />
          )}
          {stationsLoaded && (
            <UnservedJobsList
              rooms={stationsResp.unserved_jobs}
              choices={printers}
              busy={sending}
              onSend={(jobs, choice) => void sendUnserved(jobs, choice)}
            />
          )}
          {stationsLoaded && <UnservedRooms stations={stationsResp} />}
          {/* Above the table, not among its filters: it outlasts the visit,
              so a phone, which folds the filters away, must still show it. */}
          {(rooms.length > 1 || room !== '') && (
            <Select
              value={room || ANY}
              onValueChange={(v) => setRoom(v === ANY ? '' : v)}
            >
              <SelectTrigger
                className="h-9 w-auto max-w-full gap-2 self-end"
                aria-label={t('print.queue.room')}
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={ANY}>
                  {t('print.queue.filter.anyRoom')}
                </SelectItem>
                {[...new Set([...rooms, room])]
                  .filter((r) => r !== '')
                  .map((r) => (
                    <SelectItem key={r} value={r}>
                      {r}
                    </SelectItem>
                  ))}
              </SelectContent>
            </Select>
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
              room,
            ]}
            layout={isPhone ? 'fixed' : 'auto'}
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
          if (!o && !batchSubmit.submitting) closeBatch();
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
          {!!batchConfirm?.mayBePrinted && (
            <p className="text-sm text-amber-700 dark:text-amber-400">
              {t('print.queue.action.batchMayBePrinted', {
                count: batchConfirm.mayBePrinted,
              })}
            </p>
          )}
          {batchConfirm?.type === 'pin' && (
            <PrinterSelect
              choices={printers}
              allowAny
              label={t('print.queue.action.pinPlaceholder')}
              value={pinPrinter?.key}
              className="h-8 text-sm"
              onPick={setPinPrinter}
            >
              {pinPrinter === undefined
                ? t('print.queue.action.pinPlaceholder')
                : (pinPrinter?.label ?? t('print.queue.action.clearPin'))}
            </PrinterSelect>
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
              onClick={closeBatch}
            >
              {t('print.dialog.cancel')}
            </Button>
            <Button
              variant={
                batchConfirm?.type === 'cancel' ? 'destructive' : 'default'
              }
              disabled={
                batchSubmit.submitting ||
                (batchConfirm?.type === 'pin' && pinPrinter === undefined)
              }
              onClick={async () => {
                if (!batchConfirm) return;
                const target = printerRef(pinPrinter ?? null);
                if (await batchSubmit.submit(() => batchConfirm.fn(target))) {
                  closeBatch();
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
