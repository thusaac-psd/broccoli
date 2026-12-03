import {
  type ApiClient,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import {
  type ContestProblem,
  contestProblemTitle,
} from '@broccoli/web-sdk/contest';
import {
  idempotencyOutcome,
  isAlreadyDone,
  useAsyncDialog,
  useIdempotentRequest,
} from '@broccoli/web-sdk/hooks';
import { useIdentifierLabel, useTranslation } from '@broccoli/web-sdk/i18n';
import type { ProblemSummary } from '@broccoli/web-sdk/problem';
import {
  Badge,
  BulkActionBar,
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
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  Eye,
  FileCode,
  Image,
  List,
  MoreHorizontal,
  Paperclip,
  Pencil,
  Plus,
  Settings,
  Trash2,
} from 'lucide-react';
import { useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { toast } from 'sonner';

import { ResourceConfigDialog } from '@/components/config';
import { RecordLoader } from '@/components/RecordLoader';
import { AdditionalFilesDialog } from '@/features/admin/components/AdditionalFilesDialog';
import { AttachmentsDialog } from '@/features/admin/components/AttachmentsDialog';
import { CheckerSourceDialog } from '@/features/admin/components/CheckerSourceDialog';
import {
  ContestProblemsBulkActions,
  ProblemLibraryBulkActions,
} from '@/features/admin/components/ProblemBulkActions';
import { ProblemForm } from '@/features/admin/components/ProblemForm';
import { ProblemReadinessPanel } from '@/features/admin/components/ReadinessPanel';
import { TestCasesDialog } from '@/features/admin/components/TestCasesDialog';
import { invalidateReadiness } from '@/features/admin/hooks/use-readiness';
import {
  NEW_PROBLEM,
  type ProblemFormData,
  problemFormProblem,
  problemFormValues,
  problemRequestBody,
} from '@/features/admin/problem-form-values';
import { fetchContestProblems } from '@/features/contest/api/fetch-contest-problems';
import { nextProblemLabel } from '@/features/contest/utils/problem-label';
import {
  type Attachment,
  attachmentsQueryKey,
  fetchAttachments,
} from '@/features/problem/api/attachments';
import { fetchProblems } from '@/features/problem/api/fetch-problems';
import { useSelection } from '@/hooks/use-selection';
import { useTableSearchParams } from '@/hooks/use-table-search-params';
import { changedFields } from '@/lib/changed-fields';
import { toastUnsettled } from '@/lib/idempotency-feedback';

/** Offered to the content editor until the attachments load. */
const NO_ATTACHMENTS: Attachment[] = [];

const VISIBILITIES = ['all', 'public', 'hidden'] as const;
type Visibility = (typeof VISIBILITIES)[number];

function visibilityOf(value: string | null): Visibility {
  return VISIBILITIES.find((v) => v === value) ?? 'all';
}

// -- Problem Form Dialog --

async function fetchProblem(apiClient: ApiClient, id: number) {
  const { data, error } = await apiClient.GET('/problems/{id}', {
    params: { path: { id } },
  });
  if (error) throw error;
  return data;
}

export function ProblemFormDialog({
  problem,
  contestId,
  open,
  onOpenChange,
}: {
  problem?: ProblemSummary;
  /**
   * When set, a newly created problem is also attached to this contest (with
   * the next free label) so it shows up in the contest-scoped problem list.
   */
  contestId?: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const dialog = useAsyncDialog({ open, onOpenChange });

  return (
    <Dialog open={dialog.open} onOpenChange={dialog.onOpenChange}>
      <DialogContent className="max-w-2xl max-h-[90vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>
            {problem ? t('admin.editProblem') : t('admin.createProblem')}
          </DialogTitle>
          <DialogDescription>
            {problem
              ? problem.title
              : contestId
                ? t('admin.createProblemInContestDesc')
                : t('admin.createProblemDesc')}
          </DialogDescription>
        </DialogHeader>

        {problem ? (
          <RecordLoader
            key={problem.id}
            queryKey={['problem-edit', problem.id]}
            queryFn={() => fetchProblem(apiClient, problem.id)}
          >
            {(record) => (
              <>
                <ProblemReadinessPanel problemId={problem.id} />
                <ProblemDialogForm
                  problemId={problem.id}
                  contestId={contestId}
                  initial={problemFormValues(record)}
                  dialog={dialog}
                />
              </>
            )}
          </RecordLoader>
        ) : (
          <ProblemDialogForm
            contestId={contestId}
            initial={NEW_PROBLEM}
            dialog={dialog}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}

function ProblemDialogForm({
  problemId,
  contestId,
  initial,
  dialog,
}: {
  /** The problem being edited; creates a new one when absent. */
  problemId?: number;
  contestId?: number;
  initial: ProblemFormData;
  dialog: ReturnType<typeof useAsyncDialog>;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const queryClient = useQueryClient();
  const apiClient = useApiClient();
  const sendIdempotent = useIdempotentRequest();
  const [formData, setFormData] = useState(initial);
  const isEdit = problemId !== undefined;

  // Offered to the content editor for embedding; the attachments section
  // of the form reports its own load failure.
  const attachmentsQuery = useQuery({
    queryKey: attachmentsQueryKey(problemId ?? 0),
    queryFn: () => fetchAttachments(apiClient, problemId!),
    enabled: isEdit,
  });
  const attachments = attachmentsQuery.isSuccess
    ? attachmentsQuery.data
    : NO_ATTACHMENTS;

  // `unsettled`: an earlier attempt to attach it is still running or was cut
  // off, so it may or may not be in the contest yet.
  async function attachToContest(
    newProblemId: number,
  ): Promise<'attached' | 'failed' | 'unsettled'> {
    if (!contestId) return 'failed';
    const { data: existing, error: listError } = await apiClient.GET(
      '/contests/{id}/problems',
      { params: { path: { id: contestId } } },
    );
    if (listError || !existing) return 'failed';
    const label = nextProblemLabel(
      new Set(existing.map((p: ContestProblem) => p.label)),
    );
    if (!label) return 'failed';
    const body = { problem_id: newProblemId, label };
    const { error } = await sendIdempotent({ contestId, body }, (key) =>
      apiClient.POST('/contests/{id}/problems', {
        headers: { 'Idempotency-Key': key },
        params: { path: { id: contestId } },
        body,
      }),
    );
    if (!error) return 'attached';
    switch (idempotencyOutcome(error)) {
      case 'already-done':
        return 'attached';
      case 'outcome-unknown':
      case 'in-progress':
        return 'unsettled';
      case null:
        return 'failed';
    }
  }

  async function save() {
    const body = problemRequestBody(formData);
    const result = isEdit
      ? await apiClient.PATCH('/problems/{id}', {
          params: { path: { id: problemId } },
          body: changedFields(problemRequestBody(initial), body),
        })
      : await sendIdempotent(body, (key) =>
          apiClient.POST('/problems', {
            headers: { 'Idempotency-Key': key },
            body,
          }),
        );

    const refetchProblems = () => {
      queryClient.invalidateQueries({ queryKey: ['admin-problems'] });
      invalidateReadiness(queryClient);
      if (isEdit) {
        queryClient.invalidateQueries({ queryKey: ['problem', problemId] });
      }
      if (contestId) {
        queryClient.invalidateQueries({
          queryKey: ['contest-problems', contestId],
        });
      }
    };

    // Unsettled: the form stays open, so if the problem is not in the list
    // it can be sent again as it is.
    if (toastUnsettled(result.error, t, { refetch: refetchProblems })) {
      throw result.error;
    }
    if (result.error && !isAlreadyDone(result.error)) {
      toast.error(
        errorMessage(
          result.error,
          isEdit ? t('admin.editError') : t('admin.createError'),
        ),
      );
      throw result.error;
    }

    let attached: Awaited<ReturnType<typeof attachToContest>> = 'attached';
    if (!isEdit && contestId) {
      // Without data an earlier attempt created the problem, but its id was
      // lost with the response, so it cannot be attached from here.
      attached = result.data ? await attachToContest(result.data.id) : 'failed';
    }

    if (attached === 'failed') {
      toast.warning(t('toast.problem.createdNotAttached'));
    } else if (attached === 'unsettled') {
      toast.warning(t('toast.problem.createdAttachUnknown'));
    } else {
      toast.success(
        isEdit ? t('toast.problem.updated') : t('toast.problem.created'),
      );
    }
    refetchProblems();
  }

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    const problem = problemFormProblem(formData);
    if (problem) {
      toast.error(t(problem));
      return;
    }
    void dialog.submit(save);
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      <fieldset disabled={dialog.submitting} className="space-y-4">
        <ProblemForm
          data={formData}
          onChange={setFormData}
          problemId={problemId}
          attachments={isEdit ? attachments : undefined}
        />
      </fieldset>
      <DialogFooter>
        <Button type="submit" disabled={dialog.submitting}>
          {dialog.submitting
            ? t('admin.saving')
            : isEdit
              ? t('admin.save')
              : t('admin.createProblem')}
        </Button>
      </DialogFooter>
    </form>
  );
}

// -- Row actions menu (shared between global and contest column sets) --

function ProblemActionsMenu({
  onManageTestCases,
  onManageAdditionalFiles,
  onManageCheckerSource,
  onManageAttachments,
  onConfigure,
  onEdit,
  destructiveLabel,
  onDestructive,
}: {
  onManageTestCases: () => void;
  onManageAdditionalFiles: () => void;
  onManageCheckerSource: () => void;
  onManageAttachments: () => void;
  onConfigure: () => void;
  onEdit: () => void;
  destructiveLabel: string;
  onDestructive: () => void;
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
        <DropdownMenuItem onClick={onManageTestCases}>
          <List className="h-4 w-4" />
          {t('admin.manageTestCases')}
        </DropdownMenuItem>
        <DropdownMenuItem onClick={onManageAdditionalFiles}>
          <Paperclip className="h-4 w-4" />
          {t('admin.manageAdditionalFiles')}
        </DropdownMenuItem>
        <DropdownMenuItem onClick={onManageCheckerSource}>
          <FileCode className="h-4 w-4" />
          {t('admin.manageCheckerSource')}
        </DropdownMenuItem>
        <DropdownMenuItem onClick={onManageAttachments}>
          <Image className="h-4 w-4" />
          {t('admin.manageAttachments')}
        </DropdownMenuItem>
        <DropdownMenuItem onClick={onConfigure}>
          <Settings className="h-4 w-4" />
          {t('admin.configure')}
        </DropdownMenuItem>
        <DropdownMenuItem onClick={onEdit}>
          <Pencil className="h-4 w-4" />
          {t('admin.edit')}
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          className="text-destructive focus:text-destructive"
          onClick={onDestructive}
        >
          <Trash2 className="h-4 w-4" />
          {destructiveLabel}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

// -- Column hook --

function useProblemColumns({
  onEdit,
  onDelete,
  onManageTestCases,
  onManageAdditionalFiles,
  onManageAttachments,
  onManageCheckerSource,
  onConfigure,
}: {
  onEdit: (problem: ProblemSummary) => void;
  onDelete: (problem: ProblemSummary) => void;
  onManageTestCases: (problem: ProblemSummary) => void;
  onManageAdditionalFiles: (problem: ProblemSummary) => void;
  onManageAttachments: (problem: ProblemSummary) => void;
  onManageCheckerSource: (problem: ProblemSummary) => void;
  onConfigure: (problem: ProblemSummary) => void;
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
          className="font-medium hover:text-primary hover:underline"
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
      header: '',
      size: 50,
      cell: ({ row }) => (
        <ProblemActionsMenu
          onManageTestCases={() => onManageTestCases(row.original)}
          onManageAdditionalFiles={() => onManageAdditionalFiles(row.original)}
          onManageCheckerSource={() => onManageCheckerSource(row.original)}
          onManageAttachments={() => onManageAttachments(row.original)}
          onConfigure={() => onConfigure(row.original)}
          onEdit={() => onEdit(row.original)}
          destructiveLabel={t('admin.delete')}
          onDestructive={() => onDelete(row.original)}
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
  onEdit,
  onDetach,
  onManageTestCases,
  onManageAdditionalFiles,
  onManageAttachments,
  onManageCheckerSource,
  onConfigure,
}: {
  contestId: number;
  onEdit: (row: ContestProblem) => void;
  onDetach: (row: ContestProblem) => void;
  onManageTestCases: (row: ContestProblem) => void;
  onManageAdditionalFiles: (row: ContestProblem) => void;
  onManageAttachments: (row: ContestProblem) => void;
  onManageCheckerSource: (row: ContestProblem) => void;
  onConfigure: (row: ContestProblem) => void;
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
      header: '',
      size: 50,
      cell: ({ row }) => (
        <ProblemActionsMenu
          onManageTestCases={() => onManageTestCases(row.original)}
          onManageAdditionalFiles={() => onManageAdditionalFiles(row.original)}
          onManageCheckerSource={() => onManageCheckerSource(row.original)}
          onManageAttachments={() => onManageAttachments(row.original)}
          onConfigure={() => onConfigure(row.original)}
          onEdit={() => onEdit(row.original)}
          destructiveLabel={t('admin.removeFromContest')}
          onDestructive={() => onDetach(row.original)}
        />
      ),
    },
  ];
}

// -- Problems Tab --

export function AdminProblemsTab({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  const table = useTableSearchParams({
    defaultSortBy: 'created_at',
    defaultSortOrder: 'desc',
  });

  const [problemDialogOpen, setProblemDialogOpen] = useState(false);
  const [editingProblem, setEditingProblem] = useState<
    ProblemSummary | undefined
  >();
  const [testCasesDialogOpen, setTestCasesDialogOpen] = useState(false);
  const [managingProblem, setManagingProblem] = useState<
    ProblemSummary | undefined
  >();
  const [additionalFilesDialogOpen, setAdditionalFilesDialogOpen] =
    useState(false);
  const [additionalFilesProblem, setAdditionalFilesProblem] = useState<
    ProblemSummary | undefined
  >();
  const [attachmentsDialogOpen, setAttachmentsDialogOpen] = useState(false);
  const [attachmentsProblem, setAttachmentsProblem] = useState<
    ProblemSummary | undefined
  >();
  const [checkerSourceDialogOpen, setCheckerSourceDialogOpen] = useState(false);
  const [checkerSourceProblem, setCheckerSourceProblem] = useState<
    ProblemSummary | undefined
  >();
  const [configDialogOpen, setConfigDialogOpen] = useState(false);
  const [configProblem, setConfigProblem] = useState<
    ProblemSummary | undefined
  >();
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
  const problemsQueryKey = contestId
    ? ['admin-problems', 'contest', String(contestId)]
    : ['admin-problems', visibility];

  // Picked problems, kept across pages until an action takes them or the
  // list shows other problems.
  const [selected, setSelected] = useSelection<number>([
    contestId,
    visibility,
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
  const bulkBar =
    selected.size > 0 ? (
      <BulkActionBar
        selectedCount={selected.size}
        onClear={() => setSelected(new Set())}
      >
        {contestId ? (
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
        )}
      </BulkActionBar>
    ) : null;

  function handleCreateProblem() {
    setEditingProblem(undefined);
    setProblemDialogOpen(true);
  }

  function handleEditProblem(problem: ProblemSummary) {
    setEditingProblem(problem);
    setProblemDialogOpen(true);
  }

  function handleManageTestCases(problem: ProblemSummary) {
    setManagingProblem(problem);
    setTestCasesDialogOpen(true);
  }

  function handleManageAdditionalFiles(problem: ProblemSummary) {
    setAdditionalFilesProblem(problem);
    setAdditionalFilesDialogOpen(true);
  }

  function handleManageAttachments(problem: ProblemSummary) {
    setAttachmentsProblem(problem);
    setAttachmentsDialogOpen(true);
  }

  function handleManageCheckerSource(problem: ProblemSummary) {
    setCheckerSourceProblem(problem);
    setCheckerSourceDialogOpen(true);
  }

  function handleConfigure(problem: ProblemSummary) {
    setConfigProblem(problem);
    setConfigDialogOpen(true);
  }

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
        // Prefix invalidation: refreshes the global list and every
        // contest-scoped list, since the problem may appear in any of them.
        queryClient.invalidateQueries({ queryKey: ['admin-problems'] });
      },
    });
  }

  // In contest mode rows only carry the contest relationship; the management
  // dialogs need a full ProblemSummary, so resolve it on demand.
  async function resolveProblem(
    problemId: number,
  ): Promise<ProblemSummary | undefined> {
    const { data, error } = await apiClient.GET('/problems/{id}', {
      params: { path: { id: problemId } },
    });
    if (error || !data) {
      toast.error(errorMessage(error, t('toast.problem.loadError')));
      return undefined;
    }
    return data;
  }

  function forContestRow(open: (problem: ProblemSummary) => void) {
    return async (row: ContestProblem) => {
      const problem = await resolveProblem(row.problem_id);
      if (problem) open(problem);
    };
  }

  // Detach the problem from this contest; never deletes the problem itself.
  function handleDetachProblem(row: ContestProblem) {
    if (!contestId) return;
    confirm({
      title: t('admin.removeFromContestConfirm'),
      description: row.problem_title,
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
        queryClient.invalidateQueries({ queryKey: problemsQueryKey });
        queryClient.invalidateQueries({
          queryKey: ['contest-problems', contestId],
        });
      },
    });
  }

  function handleConfigureContestProblem(row: ContestProblem) {
    setConfigContestProblem(row);
    setConfigDialogOpen(true);
  }

  const columns = useProblemColumns({
    onEdit: handleEditProblem,
    onDelete: handleDeleteProblem,
    onManageTestCases: handleManageTestCases,
    onManageAdditionalFiles: handleManageAdditionalFiles,
    onManageAttachments: handleManageAttachments,
    onManageCheckerSource: handleManageCheckerSource,
    onConfigure: handleConfigure,
  });

  const contestColumns = useContestProblemColumns({
    contestId: contestId ?? 0,
    onEdit: forContestRow(handleEditProblem),
    onDetach: handleDetachProblem,
    onManageTestCases: forContestRow(handleManageTestCases),
    onManageAdditionalFiles: forContestRow(handleManageAdditionalFiles),
    onManageAttachments: forContestRow(handleManageAttachments),
    onManageCheckerSource: forContestRow(handleManageCheckerSource),
    onConfigure: handleConfigureContestProblem,
  });

  const createButton = (
    <Button size="sm" onClick={handleCreateProblem}>
      <Plus className="h-4 w-4 mr-1" />
      {t('admin.createProblem')}
    </Button>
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
          toolbar={createButton}
          selection={{
            getRowId: (row) => row.problem_id,
            selected,
            onSelectedChange: (next) => setSelected(next as Set<number>),
          }}
          rowLabel={(row) => contestProblemTitle(row, t)}
          bulkBar={bulkBar}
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
                className="h-8 w-44"
              />
              <div className="ml-auto">{createButton}</div>
            </>
          }
          selection={{
            getRowId: (row) => row.id,
            selected,
            onSelectedChange: (next) => setSelected(next as Set<number>),
          }}
          rowLabel={(row) => row.title}
          bulkBar={bulkBar}
        />
      )}
      <ProblemFormDialog
        problem={editingProblem}
        contestId={contestId}
        open={problemDialogOpen}
        onOpenChange={setProblemDialogOpen}
      />
      {managingProblem && (
        <TestCasesDialog
          problem={managingProblem}
          open={testCasesDialogOpen}
          onOpenChange={setTestCasesDialogOpen}
        />
      )}
      {additionalFilesProblem && (
        <AdditionalFilesDialog
          problem={additionalFilesProblem}
          open={additionalFilesDialogOpen}
          onOpenChange={setAdditionalFilesDialogOpen}
        />
      )}
      {attachmentsProblem && (
        <AttachmentsDialog
          problem={attachmentsProblem}
          open={attachmentsDialogOpen}
          onOpenChange={setAttachmentsDialogOpen}
        />
      )}
      {checkerSourceProblem && (
        <CheckerSourceDialog
          problem={checkerSourceProblem}
          open={checkerSourceDialogOpen}
          onOpenChange={setCheckerSourceDialogOpen}
        />
      )}
      {configProblem && (
        <ResourceConfigDialog
          scope={{ scope: 'problem', problemId: configProblem.id }}
          resourceLabel={configProblem.title}
          open={configDialogOpen}
          onOpenChange={setConfigDialogOpen}
        />
      )}
      {contestId && configContestProblem && (
        <ResourceConfigDialog
          scope={{
            scope: 'contest_problem',
            contestId,
            problemId: configContestProblem.problem_id,
          }}
          resourceLabel={contestProblemTitle(configContestProblem, t)}
          open={configDialogOpen}
          onOpenChange={setConfigDialogOpen}
        />
      )}
      {confirmDialog}
    </>
  );
}
