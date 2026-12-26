import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import {
  type ContestProblem,
  contestProblemTitle,
} from '@broccoli/web-sdk/contest';
import {
  isAlreadyDone,
  loadedData,
  SubmitEnded,
  useAsyncDialog,
  useIdempotentRequest,
  useQueryState,
  useRegistries,
  useSelection,
} from '@broccoli/web-sdk/hooks';
import { useIdentifierLabel, useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  CONTEST_MANAGE,
  PROBLEM_CREATE,
  PROBLEM_DELETE,
} from '@broccoli/web-sdk/permissions';
import type { ProblemSummary } from '@broccoli/web-sdk/problem';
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
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  FilterDropdown,
  Timestamp,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { formatKibibytes } from '@broccoli/web-sdk/utils';
import { useQueryClient } from '@tanstack/react-query';
import {
  Eye,
  ListChecks,
  MoreHorizontal,
  PackageOpen,
  Pencil,
  Plus,
  Settings,
  Shapes,
  Trash2,
} from 'lucide-react';
import { useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';
import { toast } from 'sonner';

import { ResourceConfigDialog } from '@/components/config';
import {
  ContestProblemsBulkActions,
  ProblemLibraryBulkActions,
} from '@/features/admin/components/ProblemBulkActions';
import { ProblemForm } from '@/features/admin/components/ProblemForm';
import {
  type AttachOutcome,
  useAttachToContest,
} from '@/features/admin/hooks/use-attach-to-contest';
import {
  NEW_PROBLEM,
  problemFormProblem,
  problemRequestBody,
} from '@/features/admin/problem-form-values';
import { fetchContestProblems } from '@/features/contest/api/fetch-contest-problems';
import { useContestInfo } from '@/features/contest/hooks/use-contest-info';
import { fetchProblems } from '@/features/problem/api/fetch-problems';
import { problemEditorPath } from '@/features/problem/editor-sections';
import { usePackageFormats } from '@/features/problem-import/api';
import { useTableSearchParams } from '@/hooks/use-table-search-params';
import { toastUnsettled } from '@/lib/idempotency-feedback';

const VISIBILITIES = ['all', 'public', 'hidden'] as const;
type Visibility = (typeof VISIBILITIES)[number];

/** The filter value that filters nothing. */
const ALL = 'all';

function visibilityOf(value: string | null): Visibility {
  return VISIBILITIES.find((v) => v === value) ?? 'all';
}

// -- Create Problem Dialog --

/**
 * Creates a problem from its statement and limits, then opens its editor,
 * where the rest of what it needs is filled in.
 */
export function CreateProblemDialog({
  contestId,
  open,
  onOpenChange,
}: {
  /**
   * When set, the new problem is also attached to this contest (with the
   * next free label) so it shows up in the contest-scoped problem list.
   */
  contestId?: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const dialog = useAsyncDialog({ open, onOpenChange });

  return (
    <Dialog open={dialog.open} onOpenChange={dialog.onOpenChange}>
      <DialogContent className="max-w-2xl max-h-[90vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{t('admin.createProblem')}</DialogTitle>
          <DialogDescription>
            {contestId
              ? t('admin.createProblemInContestDesc')
              : t('admin.createProblemDesc')}
          </DialogDescription>
        </DialogHeader>
        <CreateProblemForm contestId={contestId} dialog={dialog} />
      </DialogContent>
    </Dialog>
  );
}

function CreateProblemForm({
  contestId,
  dialog,
}: {
  contestId?: number;
  dialog: ReturnType<typeof useAsyncDialog>;
}) {
  const { t } = useTranslation();
  const announceChange = useAnnounceChange();
  const apiClient = useApiClient();
  const navigate = useNavigate();
  const sendIdempotent = useIdempotentRequest();
  const attachToContest = useAttachToContest();
  const [formData, setFormData] = useState(NEW_PROBLEM);

  async function save() {
    const body = problemRequestBody(formData);
    const result = await sendIdempotent(body, (key) =>
      apiClient.POST('/problems', {
        headers: { 'Idempotency-Key': key },
        body,
      }),
    );

    const refetchProblems = () => {
      void announceChange('problem-list');
      if (contestId) {
        void announceChange('contest-problems', { contest: contestId });
      }
    };

    // Unsettled: the form stays open, so if the problem is not in the list
    // it can be sent again as it is.
    if (toastUnsettled(result.error, t, { refetch: refetchProblems })) {
      throw new SubmitEnded();
    }
    if (result.error && !isAlreadyDone(result.error)) throw result.error;

    let attached: AttachOutcome = 'attached';
    if (contestId) {
      // Without data an earlier attempt created the problem, but its id was
      // lost with the response, so it cannot be attached from here.
      attached = result.data
        ? await attachToContest(contestId, result.data.id)
        : 'failed';
    }

    if (attached === 'failed') {
      toast.warning(t('toast.problem.createdNotAttached'));
    } else if (attached === 'unsettled') {
      toast.warning(t('toast.problem.createdAttachUnknown'));
    } else {
      toast.success(t('toast.problem.created'));
    }
    refetchProblems();
    if (result.data) {
      navigate(
        problemEditorPath(result.data.id, {
          contestId: attached === 'attached' ? contestId : undefined,
        }),
      );
    }
  }

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    const problem = problemFormProblem(formData);
    if (problem) {
      toast.error(t(problem));
      return;
    }
    void dialog.submit(save, t('admin.createError'));
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      <fieldset disabled={dialog.submitting} className="space-y-4">
        <ProblemForm data={formData} onChange={setFormData} />
      </fieldset>
      <DialogFooter>
        <Button type="submit" disabled={dialog.submitting}>
          {dialog.submitting ? t('admin.saving') : t('admin.createProblem')}
        </Button>
      </DialogFooter>
    </form>
  );
}

// -- Row actions menu (shared between global and contest column sets) --

function ProblemActionsMenu({
  problemId,
  contestId,
  onContestSettings,
  destructiveLabel,
  onDestructive,
}: {
  problemId: number;
  /** The contest whose list this is, which the editor then stays in. */
  contestId?: number;
  /** In a contest: opens the problem's settings in that contest. */
  onContestSettings?: () => void;
  destructiveLabel: string;
  /** Left out for a viewer who may not. */
  onDestructive?: () => void;
}) {
  const { t } = useTranslation();
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          aria-label={t('admin.actions')}
          variant="ghost"
          size="icon"
          className="h-7 w-7"
        >
          <MoreHorizontal className="h-4 w-4" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuItem asChild>
          <Link to={problemEditorPath(problemId, { contestId })}>
            <Pencil className="h-4 w-4" />
            {t('admin.editProblem')}
          </Link>
        </DropdownMenuItem>
        {onContestSettings && (
          <DropdownMenuItem onClick={onContestSettings}>
            <Settings className="h-4 w-4" />
            {t('admin.contestProblemSettings')}
          </DropdownMenuItem>
        )}
        {onDestructive && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem
              className="text-destructive focus:text-destructive"
              onClick={onDestructive}
            >
              <Trash2 className="h-4 w-4" />
              {destructiveLabel}
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

// -- Column hook --

function useProblemColumns({
  onDelete,
}: {
  /** Left out for a viewer who may not delete problems. */
  onDelete?: (problem: ProblemSummary) => void;
}): DataTableColumn<ProblemSummary>[] {
  const { t } = useTranslation();
  const label = useIdentifierLabel();
  return [
    { accessorKey: 'id', header: '#', size: 60 },
    {
      accessorKey: 'title',
      header: t('admin.field.title'),
      sortKey: 'title',
      cell: ({ row }) => (
        <Link
          to={`/problems/${row.original.id}`}
          className="block max-w-56 truncate font-medium hover:text-primary hover:underline lg:max-w-80"
          title={row.original.title}
        >
          {row.original.title}
        </Link>
      ),
    },
    {
      accessorKey: 'time_limit',
      header: t('admin.field.timeLimit'),
      size: 120,
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          {t('result.timeValue', { value: row.original.time_limit })}
        </span>
      ),
    },
    {
      accessorKey: 'memory_limit',
      header: t('admin.field.memoryLimit'),
      size: 120,
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          {formatKibibytes(row.original.memory_limit)}
        </span>
      ),
    },
    {
      accessorKey: 'problem_type',
      header: t('admin.field.problemType'),
      size: 120,
      cell: ({ row }) => (
        <Badge variant="outline">
          {label('problemType', row.original.problem_type)}
        </Badge>
      ),
    },
    {
      accessorKey: 'checker_format',
      header: t('admin.field.checkerFormat'),
      size: 120,
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          {label('checker', row.original.checker_format)}
        </span>
      ),
    },
    {
      accessorKey: 'created_at',
      header: t('admin.field.createdAt'),
      size: 180,
      sortKey: 'created_at',
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          <Timestamp value={row.original.created_at} />
        </span>
      ),
    },
    {
      id: 'actions',
      pinEnd: true,
      header: '',
      size: 50,
      cell: ({ row }) => (
        <ProblemActionsMenu
          problemId={row.original.id}
          destructiveLabel={t('admin.delete')}
          onDestructive={onDelete && (() => onDelete(row.original))}
        />
      ),
    },
  ];
}

// -- Contest-scoped column hook --
//
// Contest rows are ContestProblem relationship records (label, position,
// problem_id, problem_title), not full ProblemSummary objects, so they get
// their own column set. The destructive action detaches the problem from the
// contest instead of deleting it platform-wide.

function useContestProblemColumns({
  contestId,
  onDetach,
  onContestSettings,
}: {
  contestId: number;
  /** Left out, with the settings, for a viewer who may not manage contests. */
  onDetach?: (row: ContestProblem) => void;
  onContestSettings?: (row: ContestProblem) => void;
}): DataTableColumn<ContestProblem>[] {
  const { t } = useTranslation();
  return [
    {
      accessorKey: 'label',
      header: t('admin.field.label'),
      size: 60,
      cell: ({ row }) => (
        <span className="font-medium">{row.original.label}</span>
      ),
    },
    { accessorKey: 'problem_id', header: '#', size: 60 },
    {
      accessorKey: 'problem_title',
      header: t('admin.field.title'),
      cell: ({ row }) => (
        <Link
          to={`/contests/${contestId}/problems/${row.original.problem_id}`}
          className="font-medium hover:text-primary hover:underline"
        >
          {row.original.problem_title}
        </Link>
      ),
    },
    {
      id: 'actions',
      pinEnd: true,
      header: '',
      size: 50,
      cell: ({ row }) => (
        <ProblemActionsMenu
          problemId={row.original.problem_id}
          contestId={contestId}
          onContestSettings={
            onContestSettings && (() => onContestSettings(row.original))
          }
          destructiveLabel={t('admin.removeFromContest')}
          onDestructive={onDetach && (() => onDetach(row.original))}
        />
      ),
    },
  ];
}

// -- Problems Tab --

export function AdminProblemsTab({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const announceChange = useAnnounceChange();
  const [confirm, confirmDialog] = useConfirmDialog();
  const table = useTableSearchParams({
    defaultSortBy: 'created_at',
    defaultSortOrder: 'desc',
  });

  const [createOpen, setCreateOpen] = useState(false);
  const [configDialogOpen, setConfigDialogOpen] = useState(false);
  const [configContestProblem, setConfigContestProblem] = useState<
    ContestProblem | undefined
  >();

  // The cache key must include every input of the fetch: the global list and
  // each contest's list are different datasets and must never share an entry.
  const [searchParams, setSearchParams] = useSearchParams();
  const visibility = visibilityOf(searchParams.get('visibility'));
  const setVisibility = (next: Visibility) => {
    const params = new URLSearchParams(searchParams);
    params.delete('page');
    if (next === 'all') params.delete('visibility');
    else params.set('visibility', next);
    setSearchParams(params, { replace: true });
  };
  const problemType = searchParams.get('type') ?? ALL;
  const checkerFormat = searchParams.get('checker') ?? ALL;
  const setParam = (key: 'type' | 'checker', next: string) => {
    const params = new URLSearchParams(searchParams);
    params.delete('page');
    if (next === ALL) params.delete(key);
    else params.set(key, next);
    setSearchParams(params, { replace: true });
  };
  const registries = useRegistries();
  const { contest } = useContestInfo(contestId ?? Number.NaN);
  const identifierLabel = useIdentifierLabel();
  const registryOptions = (
    ids: readonly string[] | undefined,
    kind: 'problemType' | 'checker',
    all: string,
    current: string,
  ) => [
    { value: ALL, label: all },
    ...[...new Set([...(ids ?? []), ...(current === ALL ? [] : [current])])]
      .sort()
      .map((id) => ({ value: id, label: identifierLabel(kind, id) })),
  ];
  const problemsQueryKey = contestId
    ? (['admin-problems', 'contest', String(contestId)] as const)
    : (['admin-problems', visibility, problemType, checkerFormat] as const);

  // Picked problems, kept across pages until an action takes them or the
  // list shows other problems.
  const [selected, setSelected] = useSelection<number>([
    contestId,
    visibility,
    problemType,
    checkerFormat,
    searchParams.get('query'),
  ]);
  const dropFromSelection = (ids: number[]) =>
    setSelected((prev) => {
      const next = new Set(prev);
      for (const id of ids) next.delete(id);
      return next;
    });
  // A picked problem's name, from the list pages it was picked on.
  const nameOf = (id: number) => {
    for (const [, page] of queryClient.getQueriesData<{
      data: {
        id?: number;
        problem_id?: number;
        title?: string;
        problem_title?: string | null;
      }[];
    }>({ queryKey: problemsQueryKey })) {
      const row = page?.data.find((r) => (r.problem_id ?? r.id) === id);
      const name = row?.title ?? row?.problem_title;
      if (name) return name;
    }
    return `#${id}`;
  };
  const bulkActions = contestId ? (
    <ContestProblemsBulkActions
      contestId={contestId}
      selected={selected}
      onDone={dropFromSelection}
    />
  ) : (
    <ProblemLibraryBulkActions
      selected={selected}
      nameOf={nameOf}
      onDone={dropFromSelection}
    />
  );

  function handleDeleteProblem(problem: ProblemSummary) {
    confirm({
      title: t('admin.deleteConfirm'),
      description: problem.title,
      confirmLabel: t('admin.delete'),
      destructive: true,
      failureMessage: t('toast.problem.deleteError'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE('/problems/{id}', {
          params: { path: { id: problem.id } },
        });
        if (error) throw error;
        toast.success(t('toast.problem.deleted'));
        void announceChange('problem-list');
      },
    });
  }

  // Detach the problem from this contest; never deletes the problem itself.
  function handleDetachProblem(row: ContestProblem) {
    if (!contestId) return;
    confirm({
      title: t('admin.removeFromContestTitle', {
        problem: `${row.label}. ${row.problem_title}`,
      }),
      description: t('admin.removeFromContestConfirm'),
      confirmLabel: t('admin.removeFromContest'),
      destructive: true,
      failureMessage: t('toast.problem.removeError'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE(
          '/contests/{id}/problems/{problem_id}',
          { params: { path: { id: contestId, problem_id: row.problem_id } } },
        );
        if (error) throw error;
        toast.success(t('toast.problem.removed'));
        void announceChange('contest-problems', { contest: contestId });
      },
    });
  }

  function handleContestSettings(row: ContestProblem) {
    setConfigContestProblem(row);
    setConfigDialogOpen(true);
  }

  const canManageContests = !!user?.permissions.includes(CONTEST_MANAGE);
  const canDelete = !!user?.permissions.includes(PROBLEM_DELETE);
  const columns = useProblemColumns({
    onDelete: canDelete ? handleDeleteProblem : undefined,
  });

  const contestColumns = useContestProblemColumns({
    contestId: contestId ?? 0,
    onDetach: canManageContests ? handleDetachProblem : undefined,
    onContestSettings: canManageContests ? handleContestSettings : undefined,
  });

  // Importing sits beside creating: both add problems, one from scratch and
  // one from another system's package. It shows only when a plugin reads
  // some package format and the user may create problems.
  const canCreate = !!user?.permissions.includes(PROBLEM_CREATE);
  // Creating or importing one in a contest also adds it to the contest.
  const canAdd = canCreate && (!contestId || canManageContests);
  const formats = loadedData(
    useQueryState(usePackageFormats({ enabled: canAdd })),
  );
  const createButton = canAdd && (
    <div className="flex items-center gap-2">
      {formats && formats.length > 0 && (
        <Button size="sm" variant="outline" asChild>
          <Link
            to={
              contestId
                ? `/contests/${contestId}/problems/import`
                : '/problems/import'
            }
          >
            <PackageOpen className="h-4 w-4 mr-1" />
            {t('packageImport.open')}
          </Link>
        </Button>
      )}
      <Button size="sm" onClick={() => setCreateOpen(true)}>
        <Plus className="h-4 w-4 mr-1" />
        {t('admin.createProblem')}
      </Button>
    </div>
  );

  return (
    <>
      {contestId ? (
        <DataTable
          columns={contestColumns}
          queryKey={problemsQueryKey}
          fetchFn={(api, params) =>
            fetchContestProblems(api, { ...params, contestId })
          }
          searchable
          searchPlaceholder={t('problems.searchContestPlaceholder')}
          defaultPerPage={20}
          emptyMessage={t('admin.noProblems')}
          state={table.state}
          onPageChange={table.setPage}
          onSearchChange={table.setSearch}
          onSortChange={table.setSort}
          actions={createButton}
          // Taking them out of the contest is all a selection is for.
          selection={
            canManageContests
              ? {
                  getRowId: (row) => row.problem_id,
                  selected,
                  onSelectedChange: (next) => setSelected(next as Set<number>),
                }
              : undefined
          }
          rowLabel={(row) => contestProblemTitle(row, t)}
          bulkActions={bulkActions}
        />
      ) : (
        <DataTable
          columns={columns}
          queryKey={problemsQueryKey}
          fetchFn={(api, params) =>
            fetchProblems(api, {
              ...params,
              isPublic:
                visibility === 'all' ? undefined : visibility === 'public',
              problemType: problemType === ALL ? undefined : problemType,
              checkerFormat: checkerFormat === ALL ? undefined : checkerFormat,
            })
          }
          searchable
          searchPlaceholder={t('problems.searchPlaceholder')}
          defaultPerPage={20}
          defaultSortBy="created_at"
          defaultSortOrder="desc"
          emptyMessage={t('admin.noProblems')}
          state={table.state}
          onPageChange={table.setPage}
          onSearchChange={table.setSearch}
          onSortChange={table.setSort}
          toolbar={
            <>
              <FilterDropdown
                icon={<Eye className="h-4 w-4" />}
                value={visibility}
                options={VISIBILITIES.map((v) => ({
                  value: v,
                  label: t(`problems.visibility.${v}`),
                }))}
                onChange={(next) => setVisibility(visibilityOf(next))}
              />
              <FilterDropdown
                icon={<Shapes className="h-4 w-4" />}
                value={problemType}
                options={registryOptions(
                  registries.data?.problem_types,
                  'problemType',
                  t('problems.filter.allTypes'),
                  problemType,
                )}
                onChange={(next) => setParam('type', next)}
              />
              <FilterDropdown
                icon={<ListChecks className="h-4 w-4" />}
                value={checkerFormat}
                options={registryOptions(
                  registries.data?.checker_formats,
                  'checker',
                  t('problems.filter.allCheckers'),
                  checkerFormat,
                )}
                onChange={(next) => setParam('checker', next)}
              />
            </>
          }
          filtersActive={
            visibility !== 'all' || problemType !== ALL || checkerFormat !== ALL
          }
          onClearFilters={() => {
            const params = new URLSearchParams(searchParams);
            for (const key of ['visibility', 'type', 'checker', 'page'])
              params.delete(key);
            setSearchParams(params, { replace: true });
          }}
          actions={createButton}
          selection={
            canManageContests || canDelete
              ? {
                  getRowId: (row) => row.id,
                  selected,
                  onSelectedChange: (next) => setSelected(next as Set<number>),
                }
              : undefined
          }
          rowLabel={(row) => row.title}
          bulkActions={bulkActions}
        />
      )}
      <CreateProblemDialog
        contestId={contestId}
        open={createOpen}
        onOpenChange={setCreateOpen}
      />
      {contestId && configContestProblem && (
        <ResourceConfigDialog
          scope={{
            scope: 'contest_problem',
            contestId,
            problemId: configContestProblem.problem_id,
          }}
          resourceLabel={contestProblemTitle(configContestProblem, t)}
          contestType={contest?.contest_type}
          open={configDialogOpen}
          onOpenChange={setConfigDialogOpen}
        />
      )}
      {confirmDialog}
    </>
  );
}
