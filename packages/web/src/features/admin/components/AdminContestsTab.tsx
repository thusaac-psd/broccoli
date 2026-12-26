import {
  API_LIMITS,
  type ApiClient,
  serverNow,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import type { ContestProblem, ContestSummary } from '@broccoli/web-sdk/contest';
import {
  isAlreadyDone,
  loadedData,
  registryChoiceLabel,
  registryChoices,
  type ServerTableParams,
  useAsyncDialog,
  useAsyncSubmit,
  useDebouncedValue,
  useIdempotentRequest,
  useQueryState,
  useRegistries,
  useSelection,
} from '@broccoli/web-sdk/hooks';
import {
  useFormat,
  useIdentifierLabel,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import { CONTEST_CREATE, CONTEST_DELETE } from '@broccoli/web-sdk/permissions';
import type { ProblemSummary } from '@broccoli/web-sdk/problem';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  Badge,
  Button,
  DataTable,
  type DataTableColumn,
  DateTimePicker,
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
  Input,
  Label,
  QueryErrorState,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Separator,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
  Timestamp,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { cn, formatKibibytes } from '@broccoli/web-sdk/utils';
import {
  keepPreviousData,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query';
import {
  ArrowDown,
  ArrowUp,
  CalendarClock,
  Check,
  Eye,
  EyeOff,
  MoreHorizontal,
  Plus,
  Search,
  Settings,
  Shapes,
  Trash2,
} from 'lucide-react';
import { Fragment, type ReactNode, useEffect, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';
import { toast } from 'sonner';

import { ResourceConfigDialog, useUnsavedEdits } from '@/components/config';
import { Markdown } from '@/components/Markdown';
import { MarkdownEditor } from '@/components/MarkdownEditor';
import { RecordLoader } from '@/components/RecordLoader';
import { keptLine, keptRecords } from '@/features/admin/bulk-outcome';
import { ContestReadinessPanel } from '@/features/admin/components/ReadinessPanel';
import { SwitchField } from '@/features/admin/components/SwitchField';
import {
  type ContestAction,
  useContestActions,
} from '@/features/contest/components/contest-actions';
import { ContestSlotProvider } from '@/features/contest/components/ContestSlotProvider';
import { PublicRankingLink } from '@/features/contest/components/PublicRankingLink';
import { nextProblemLabel } from '@/features/contest/utils/problem-label';
import { getContestStatus } from '@/features/contest/utils/status';
import { fetchContestSubmissions } from '@/features/submission/api/fetch-contest-submissions';
import { useTableSearchParams } from '@/hooks/use-table-search-params';
import { changedFields } from '@/lib/changed-fields';
import type { MessageKey } from '@/lib/i18n/catalog';
import { toastUnsettled } from '@/lib/idempotency-feedback';

const NO_CONTEST_PROBLEMS: ContestProblem[] = [];
const NO_PROBLEMS: ProblemSummary[] = [];

// -- Data fetcher --

const PHASES = [
  'all',
  'unactivated',
  'upcoming',
  'running',
  'ended',
  'deactivated',
] as const;
type PhaseFilter = (typeof PHASES)[number];

function phaseOf(value: string | null): PhaseFilter {
  return PHASES.find((p) => p === value) ?? 'all';
}

const PHASE_LABELS = {
  all: 'contests.phase.all',
  unactivated: 'contests.draft',
  upcoming: 'contests.upcoming',
  running: 'contests.running',
  ended: 'contests.ended',
  deactivated: 'contests.deactivated',
} as const satisfies Record<PhaseFilter, MessageKey>;

/** The type filter's value that filters nothing. */
const ALL_TYPES = 'all';

async function fetchContests(
  apiClient: ApiClient,
  params: ServerTableParams & { phase?: string; contestType?: string },
) {
  const { data, error } = await apiClient.GET('/contests', {
    params: {
      query: {
        page: params.page,
        per_page: params.per_page,
        search: params.search,
        sort_by: params.sort_by,
        sort_order: params.sort_order,
        phase: params.phase,
        contest_type: params.contestType,
      },
    },
  });
  if (error) throw error;
  return { data: data.data, pagination: data.pagination };
}

// -- Problem Preview Dialog --

function ProblemPreviewDialog({
  problemId,
  open,
  onOpenChange,
}: {
  problemId: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-3xl max-h-[85vh] flex flex-col">
        <RecordLoader
          key={problemId}
          allowCached
          queryKey={['problem-preview', problemId]}
          queryFn={async () => {
            const { data, error } = await apiClient.GET('/problems/{id}', {
              params: { path: { id: problemId } },
            });
            if (error) throw error;
            return data;
          }}
        >
          {(problem) => (
            <>
              <DialogHeader>
                <DialogTitle>
                  {t('admin.problemPreview.title', {
                    id: problem.id,
                    title: problem.title,
                  })}
                </DialogTitle>
                <DialogDescription>
                  {t('admin.problemPreview.limits', {
                    time: problem.time_limit,
                    memory: formatKibibytes(problem.memory_limit),
                  })}
                </DialogDescription>
              </DialogHeader>
              <div className="overflow-y-auto flex-1 pr-2">
                <Markdown>{problem.content}</Markdown>
              </div>
            </>
          )}
        </RecordLoader>
      </DialogContent>
    </Dialog>
  );
}

// -- Contest Form Dialog --

interface ContestFormValues {
  title: string;
  description: string;
  activateTime?: Date;
  startTime?: Date;
  endTime?: Date;
  deactivateTime?: Date;
  isPublic: boolean;
  submissionsVisible: boolean;
  showCompileOutput: boolean;
  showParticipantsList: boolean;
  publicResults: boolean;
  contestType: string;
}

const NEW_CONTEST: ContestFormValues = {
  title: '',
  description: '',
  isPublic: false,
  submissionsVisible: false,
  showCompileOutput: true,
  showParticipantsList: true,
  publicResults: false,
  contestType: '',
};

function toDate(value: string | null | undefined): Date | undefined {
  return value ? new Date(value) : undefined;
}

async function fetchContest(apiClient: ApiClient, id: number) {
  const { data, error } = await apiClient.GET('/contests/{id}', {
    params: { path: { id } },
  });
  if (error) throw error;
  return data;
}

function contestFormValues(
  contest: Awaited<ReturnType<typeof fetchContest>>,
): ContestFormValues {
  return {
    title: contest.title,
    description: contest.description,
    activateTime: toDate(contest.activate_time),
    startTime: toDate(contest.start_time),
    endTime: toDate(contest.end_time),
    deactivateTime: toDate(contest.deactivate_time),
    isPublic: contest.is_public,
    submissionsVisible: contest.submissions_visible,
    showCompileOutput: contest.show_compile_output,
    showParticipantsList: contest.show_participants_list,
    publicResults: contest.public_results,
    contestType: contest.contest_type ?? '',
  };
}

/** The create and update request body for validated `values`. */
function contestRequestBody(values: ContestFormValues) {
  return {
    title: values.title,
    description: values.description,
    activate_time: values.activateTime?.toISOString() ?? null,
    start_time: values.startTime!.toISOString(),
    end_time: values.endTime!.toISOString(),
    deactivate_time: values.deactivateTime?.toISOString() ?? null,
    is_public: values.isPublic,
    submissions_visible: values.submissionsVisible,
    show_compile_output: values.showCompileOutput,
    show_participants_list: values.showParticipantsList,
    public_results: values.publicResults,
    contest_type: values.contestType,
  };
}

/** The i18n key of the first problem with `values`, or null when valid. */
function contestFormProblem(values: ContestFormValues): MessageKey | null {
  const { title, startTime, endTime, activateTime, deactivateTime } = values;
  if (!title.trim()) return 'validation.titleRequired';
  if (!startTime || !endTime) return 'validation.startEndTimeRequired';
  if (startTime >= endTime) return 'validation.startBeforeEnd';
  if (activateTime && activateTime > startTime) {
    return 'validation.activateBeforeStart';
  }
  if (deactivateTime && deactivateTime < endTime) {
    return 'validation.deactivateAfterEnd';
  }
  if (!values.contestType) return 'validation.contestTypeRequiredForContest';
  return null;
}

/** Creates a contest; an existing one is edited in its settings. */
export function CreateContestDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const dialog = useAsyncDialog({ open, onOpenChange });

  return (
    <Dialog open={dialog.open} onOpenChange={dialog.onOpenChange}>
      <DialogContent className="max-w-2xl max-h-[90vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{t('admin.createContest')}</DialogTitle>
          <DialogDescription>{t('admin.createContestDesc')}</DialogDescription>
        </DialogHeader>
        <ContestForm initial={NEW_CONTEST} dialog={dialog} />
      </DialogContent>
    </Dialog>
  );
}

function ContestForm({
  contestId,
  pausedMs = 0,
  initial,
  dialog,
}: {
  /** The contest being edited; creates a new one when absent. */
  contestId?: number;
  /** How long the contest's finished pauses push its end back. */
  pausedMs?: number;
  initial: ContestFormValues;
  /** Runs the save; a dialog closes on success, a settings panel stays. */
  dialog: Pick<ReturnType<typeof useAsyncSubmit>, 'submitting' | 'submit'>;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const label = useIdentifierLabel();
  const errorMessage = useErrorMessage();
  const announceChange = useAnnounceChange();
  const apiClient = useApiClient();
  const sendIdempotent = useIdempotentRequest();
  const navigate = useNavigate();
  const registriesQuery = useRegistries();
  // A stored contest type this server does not register stays chosen,
  // shown as unavailable, and nothing is cleared while the registries load.
  const registries = useQueryState(registriesQuery);
  const registeredTypes = loadedData(registries)?.contest_types;
  const [values, setValues] = useState(initial);
  // What the server holds: the record the form opened on, then each save.
  // An edit sends only what differs from it, and the settings panel stays
  // open across saves, so it must follow them.
  const [saved, setSaved] = useState(initial);
  const isEdit = contestId !== undefined;
  useUnsavedEdits(isEdit && JSON.stringify(values) !== JSON.stringify(saved));
  // The server fixes a contest's type at its first submission
  // (CONTEST_TYPE_LOCKED), so the form shows it read-only from then on, and
  // until it knows the contest has none.
  const typeLock = useQuery({
    queryKey: ['contest-has-submissions', contestId],
    queryFn: async () =>
      (
        await fetchContestSubmissions(apiClient, {
          contestId: contestId!,
          cursor: null,
          per_page: 1,
          sort_by: 'created_at',
          sort_order: 'desc',
        })
      ).data.length > 0,
    enabled: isEdit,
  });
  const contestTypeLocked = typeLock.data === true;
  const contestTypeReadOnly = isEdit && typeLock.data !== false;

  const set =
    <K extends keyof ContestFormValues>(field: K) =>
    (value: ContestFormValues[K]) =>
      setValues((prev) => ({ ...prev, [field]: value }));

  async function save() {
    const sent = values;
    const body = contestRequestBody(sent);

    const result = isEdit
      ? await apiClient.PATCH('/contests/{id}', {
          params: { path: { id: contestId } },
          body: changedFields(contestRequestBody(saved), body),
        })
      : await sendIdempotent(body, (key) =>
          apiClient.POST('/contests', {
            headers: { 'Idempotency-Key': key },
            body,
          }),
        );

    const refetch = () =>
      isEdit
        ? announceChange('contests', { contest: contestId })
        : announceChange('contest-list');
    // Unsettled: the form stays open, so if the contest is not in the list
    // it can be sent again as it is.
    if (toastUnsettled(result.error, t, { refetch })) throw result.error;
    if (result.error && !isAlreadyDone(result.error)) {
      toast.error(
        errorMessage(
          result.error,
          isEdit ? t('admin.editError') : t('admin.createError'),
        ),
      );
      throw result.error;
    }
    toast.success(
      isEdit ? t('toast.contest.updated') : t('toast.contest.created'),
    );
    if (isEdit) {
      setSaved(sent);
    }
    refetch();
    // Problems, contestants and activation are set inside the contest.
    if (!isEdit && result.data) navigate(`/contests/${result.data.id}`);
  }

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    const problem = contestFormProblem(values);
    if (problem) {
      toast.error(t(problem));
      return;
    }
    void dialog.submit(save);
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      <fieldset disabled={dialog.submitting} className="space-y-4">
        <div className="space-y-2">
          <Label htmlFor="contest-title">{t('admin.field.title')}</Label>
          <Input
            id="contest-title"
            value={values.title}
            onChange={(e) => set('title')(e.target.value)}
            required
            maxLength={API_LIMITS.titleMaxChars}
            placeholder={t('admin.contest.titlePlaceholder')}
          />
        </div>

        <div className="space-y-2">
          <Label htmlFor="contest-description">
            {t('admin.field.description')}
          </Label>
          <MarkdownEditor
            id="contest-description"
            value={values.description}
            onChange={set('description')}
            minHeight={150}
            placeholder={t('admin.contest.descriptionPlaceholder')}
          />
        </div>

        <div className="grid grid-cols-1 gap-x-4 gap-y-4 sm:grid-cols-2">
          <div className="grid content-start gap-2">
            <div className="flex h-5 items-center justify-between gap-2">
              <Label htmlFor="contest-activate">
                {t('admin.field.activateTime')}
              </Label>
              <Button
                type="button"
                variant="link"
                size="sm"
                className="h-5 p-0 text-xs"
                onClick={() => set('activateTime')(new Date(serverNow()))}
              >
                {t('admin.contest.activateNow')}
              </Button>
            </div>
            <DateTimePicker
              id="contest-activate"
              value={values.activateTime}
              onChange={set('activateTime')}
              placeholder={t('admin.contest.notActivated')}
            />
          </div>
          <div className="grid content-start gap-2">
            <div className="flex h-5 items-center">
              <Label htmlFor="contest-deactivate">
                {t('admin.field.deactivateTime')}
              </Label>
            </div>
            <DateTimePicker
              id="contest-deactivate"
              value={values.deactivateTime}
              onChange={set('deactivateTime')}
              placeholder={t('admin.contest.neverDeactivates')}
            />
          </div>
          <p className="-mt-2 text-xs text-muted-foreground sm:col-span-2">
            {t('admin.contest.activateTimeHelp')}
          </p>
          <div className="grid content-start gap-2">
            <div className="flex h-5 items-center">
              <Label htmlFor="contest-start">
                {t('admin.field.startTime')}
              </Label>
            </div>
            <DateTimePicker
              id="contest-start"
              value={values.startTime}
              onChange={set('startTime')}
              placeholder={t('admin.field.startTime')}
            />
          </div>
          <div className="grid content-start gap-2">
            <div className="flex h-5 items-center">
              <Label htmlFor="contest-end">{t('admin.field.endTime')}</Label>
            </div>
            <DateTimePicker
              id="contest-end"
              value={values.endTime}
              onChange={set('endTime')}
              placeholder={t('admin.field.endTime')}
            />
            {pausedMs > 0 && values.endTime && (
              <p className="text-xs text-muted-foreground">
                {t('admin.contest.endsWithPauses', {
                  time: format.dateTime(
                    new Date(values.endTime.getTime() + pausedMs),
                  ),
                })}
              </p>
            )}
          </div>
        </div>

        <div className="space-y-2">
          <Label htmlFor="contest-type">{t('admin.field.contestType')}</Label>
          <Select
            value={values.contestType || undefined}
            onValueChange={set('contestType')}
            disabled={contestTypeReadOnly}
          >
            <SelectTrigger
              id="contest-type"
              aria-describedby={
                contestTypeLocked ? 'contest-type-locked' : undefined
              }
            >
              <SelectValue placeholder={t('admin.field.selectPlaceholder')} />
            </SelectTrigger>
            <SelectContent>
              {registryChoices(registeredTypes, values.contestType).map(
                (choice) => (
                  <SelectItem key={choice.value} value={choice.value}>
                    {registryChoiceLabel(
                      choice,
                      label('contestType', choice.value),
                      t,
                    )}
                  </SelectItem>
                ),
              )}
            </SelectContent>
          </Select>
          {registries.status === 'error' && (
            <QueryErrorState state={registries} className="py-4" />
          )}
          {contestTypeLocked && (
            <p
              id="contest-type-locked"
              className="text-xs text-muted-foreground"
            >
              {t('admin.contest.contestTypeLocked')}
            </p>
          )}
        </div>

        <Separator />

        <div className="space-y-3">
          <Label className="text-sm text-muted-foreground">
            {t('admin.field.options')}
          </Label>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <SwitchField
              id="contest-public"
              label={t('admin.field.isPublic')}
              description={t('admin.field.isPublicDescription')}
              checked={values.isPublic}
              onCheckedChange={set('isPublic')}
            />
            <SwitchField
              id="contest-submissions"
              label={t('admin.field.submissionsVisible')}
              description={t('admin.field.submissionsVisibleDescription')}
              checked={values.submissionsVisible}
              onCheckedChange={set('submissionsVisible')}
            />
            <SwitchField
              id="contest-compile"
              label={t('admin.field.showCompileOutput')}
              description={t('admin.field.showCompileOutputDescription')}
              checked={values.showCompileOutput}
              onCheckedChange={set('showCompileOutput')}
            />
            <SwitchField
              id="contest-participants"
              label={t('admin.field.showParticipantsList')}
              description={t('admin.field.showParticipantsListDescription')}
              checked={values.showParticipantsList}
              onCheckedChange={set('showParticipantsList')}
            />
            <SwitchField
              id="contest-public-results"
              label={t('admin.field.publicResults')}
              description={t('admin.field.publicResultsDescription')}
              checked={values.publicResults}
              onCheckedChange={set('publicResults')}
            />
          </div>
          {contestId !== undefined && values.publicResults && (
            <PublicRankingLink contestId={contestId} />
          )}
        </div>
      </fieldset>

      <DialogFooter>
        <Button type="submit" disabled={dialog.submitting}>
          {dialog.submitting
            ? t('admin.saving')
            : isEdit
              ? t('admin.save')
              : t('admin.createContest')}
        </Button>
      </DialogFooter>
    </form>
  );
}

/**
 * A contest's title, times, type and options, edited in place: saving keeps
 * the panel open, as it sits beside the contest's other settings.
 */
export function ContestDetailsPanel({ contest }: { contest: ContestSummary }) {
  const apiClient = useApiClient();
  const submitter = useAsyncSubmit();
  return (
    <RecordLoader
      key={contest.id}
      queryKey={['contest-edit', contest.id]}
      queryFn={() => fetchContest(apiClient, contest.id)}
    >
      {(record) => (
        <ContestForm
          contestId={contest.id}
          pausedMs={
            Date.parse(record.timeline.ends_at) - Date.parse(record.end_time)
          }
          initial={contestFormValues(record)}
          dialog={submitter}
        />
      )}
    </RecordLoader>
  );
}

// -- Contest Problems Dialog --

/** A problem's label in the contest, saved when the field is left or on Enter. */
function ProblemLabelInput({
  contestId,
  problem,
  onSaved,
}: {
  contestId: number;
  problem: ContestProblem;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const [label, setLabel] = useState(problem.label);
  const save = useMutation({
    mutationFn: async (label: string) => {
      const { error } = await apiClient.PATCH(
        '/contests/{id}/problems/{problem_id}',
        {
          params: { path: { id: contestId, problem_id: problem.problem_id } },
          body: { label },
        },
      );
      if (error) throw error;
    },
    onSuccess: onSaved,
    onError: (error: unknown) => {
      setLabel(problem.label);
      toast.error(errorMessage(error, t('admin.contestProblems.labelError')));
    },
  });
  const commit = () => {
    const next = label.trim();
    if (!next || next === problem.label) setLabel(problem.label);
    else save.mutate(next);
  };
  return (
    <Input
      aria-label={t('admin.contestProblems.labelOf', {
        problem: problem.problem_title ?? problem.label,
      })}
      className="h-7 w-14 px-2 text-sm font-medium"
      value={label}
      maxLength={API_LIMITS.problemLabelMaxChars}
      disabled={save.isPending}
      onChange={(e) => setLabel(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') e.currentTarget.blur();
      }}
    />
  );
}

export function ContestProblemsDialog({
  contest,
  open,
  onOpenChange,
}: {
  contest: ContestSummary;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const announceChange = useAnnounceChange();
  const contestProblemsKey = ['contest-problems', contest.id] as const;
  const apiClient = useApiClient();
  const sendIdempotent = useIdempotentRequest();
  const [confirm, confirmDialog] = useConfirmDialog();

  const contestProblemsQuery = useQuery({
    queryKey: contestProblemsKey,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}/problems', {
        params: { path: { id: contest.id } },
      });
      if (error) throw error;
      return data;
    },
    enabled: open,
  });
  const contestProblems = contestProblemsQuery.data ?? NO_CONTEST_PROBLEMS;

  const [search, setSearch] = useState('');
  const term = useDebouncedValue(search.trim(), 250);
  // The server searches the whole problem set; the list shows the first page
  // of what matches and says when there is more.
  const allProblemsQuery = useQuery({
    queryKey: ['all-problems-for-contest', contest.id, term],
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/problems', {
        params: {
          query: {
            page: 1,
            per_page: API_LIMITS.pageMax,
            search: term || undefined,
          },
        },
      });
      if (error) throw error;
      return data;
    },
    placeholderData: keepPreviousData,
    enabled: open,
  });
  const allProblems = allProblemsQuery.data?.data ?? NO_PROBLEMS;
  const moreProblems =
    (allProblemsQuery.data?.pagination.total ?? 0) - allProblems.length;

  const [addingId, setAddingId] = useState<number | null>(null);
  const [errorMsg, setErrorMsg] = useState('');
  const [previewProblemId, setPreviewProblemId] = useState<number | null>(null);
  const [configCPOpen, setConfigCPOpen] = useState(false);
  const [configProblemId, setConfigProblemId] = useState<number | null>(null);
  // Adding or removing a problem, or saving one of its configs, changes
  // what the contest's configs are checked against.
  const refetchContestProblems = () => {
    void announceChange('contest-problems', { contest: contest.id });
  };

  useEffect(() => {
    if (open) {
      setSearch('');
      setErrorMsg('');
      setPreviewProblemId(null);
      setConfigCPOpen(false);
      setConfigProblemId(null);
    }
  }, [open]);

  const addedProblemIds = new Set(
    contestProblems.map((p: ContestProblem) => p.problem_id),
  );
  const usedLabels = new Set(
    contestProblems.map((p: ContestProblem) => p.label),
  );

  // Those still to add first, each group newest first as the server sends it.
  const filteredProblems = [
    ...allProblems.filter((p) => !addedProblemIds.has(p.id)),
    ...allProblems.filter((p) => addedProblemIds.has(p.id)),
  ];

  async function handleAdd(problemId: number) {
    const autoLabel = nextProblemLabel(usedLabels);
    if (!autoLabel) return;
    setAddingId(problemId);
    setErrorMsg('');
    const body = { problem_id: problemId, label: autoLabel };
    const { error: apiError } = await sendIdempotent(
      { contestId: contest.id, body },
      (key) =>
        apiClient.POST('/contests/{id}/problems', {
          headers: { 'Idempotency-Key': key },
          params: { path: { id: contest.id } },
          body,
        }),
    );
    setAddingId(null);
    if (
      toastUnsettled(apiError, t, {
        refetch: refetchContestProblems,
      })
    ) {
      return;
    }
    if (apiError && !isAlreadyDone(apiError)) {
      toast.error(errorMessage(apiError, t('toast.problem.addError')));
    } else {
      toast.success(t('toast.problem.added'));
      refetchContestProblems();
    }
  }

  const reorder = useMutation({
    mutationFn: async (body: { problem_ids: number[]; relabel: boolean }) => {
      const { error } = await apiClient.PUT('/contests/{id}/problems/reorder', {
        params: { path: { id: contest.id } },
        body,
      });
      if (error) throw error;
    },
    onError: (error: unknown) => {
      toast.error(errorMessage(error, t('admin.contestProblems.orderError')));
    },
    onSettled: refetchContestProblems,
  });
  const order = contestProblems.map((p) => p.problem_id);
  const move = (index: number, by: -1 | 1) => {
    const next = [...order];
    [next[index], next[index + by]] = [next[index + by], next[index]];
    reorder.mutate({ problem_ids: next, relabel: false });
  };
  // Whether the labels read A, B, C… down the list, as a contestant expects.
  const labelsInOrder = contestProblems.every(
    (p, index) =>
      p.label ===
      nextProblemLabel(
        new Set(contestProblems.slice(0, index).map((q) => q.label)),
      ),
  );
  const relabel = () =>
    confirm({
      title: t('admin.contestProblems.relabelTitle'),
      description: t('admin.contestProblems.relabelDesc'),
      confirmLabel: t('admin.contestProblems.relabel'),
      failureMessage: t('admin.contestProblems.orderError'),
      onConfirm: () =>
        reorder.mutateAsync({ problem_ids: order, relabel: true }),
    });

  function handleRemove(problem: ContestProblem) {
    confirm({
      title: t('admin.removeFromContestTitle', {
        problem: `${problem.label}. ${problem.problem_title}`,
      }),
      description: t('admin.removeFromContestConfirm'),
      confirmLabel: t('admin.removeFromContest'),
      destructive: true,
      failureMessage: t('toast.problem.removeError'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE(
          '/contests/{id}/problems/{problem_id}',
          {
            params: {
              path: { id: contest.id, problem_id: problem.problem_id },
            },
          },
        );
        if (error) throw error;
        toast.success(t('toast.problem.removed'));
        refetchContestProblems();
      },
    });
  }

  const contestProblemsState = useQueryState(contestProblemsQuery);
  const allProblemsState = useQueryState(allProblemsQuery);
  const isLoading =
    contestProblemsState.status === 'loading' ||
    allProblemsState.status === 'loading';
  // Either list failing leaves the dialog unable to show what is added.
  const failed = [contestProblemsState, allProblemsState].find(
    (state) => state.status === 'error',
  );

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-2xl max-h-[90vh] flex flex-col">
        <DialogHeader>
          <DialogTitle>{t('admin.contestProblems')}</DialogTitle>
          <DialogDescription>{contest.title}</DialogDescription>
        </DialogHeader>

        <ContestReadinessPanel contestId={contest.id} enabled={open} />

        {!isLoading && contestProblems.length > 0 && (
          <div className="rounded-md border overflow-y-auto max-h-60">
            <table className="w-full text-sm">
              <thead>
                <tr className={TABLE_HEAD_ROW}>
                  <th className={cn(TABLE_HEAD_CELL, 'w-16')}>
                    {t('admin.field.label')}
                  </th>
                  <th className={TABLE_HEAD_CELL}>{t('admin.field.title')}</th>
                  <th className={cn(TABLE_HEAD_CELL, 'text-right w-20')} />
                </tr>
              </thead>
              <tbody>
                {contestProblems.map((p: ContestProblem, index) => (
                  <tr
                    key={p.problem_id}
                    className="border-b last:border-0 hover:bg-muted/30"
                  >
                    <td className="px-3 py-1.5">
                      <ProblemLabelInput
                        // Follows the server's label, a refused edit included.
                        key={`${p.problem_id}:${p.label}`}
                        contestId={contest.id}
                        problem={p}
                        onSaved={refetchContestProblems}
                      />
                    </td>
                    <td className="px-3 py-2">{p.problem_title}</td>
                    <td className="px-3 py-2 text-right">
                      <div className="flex items-center justify-end gap-1">
                        <Button
                          aria-label={t('admin.contestProblems.moveUp', {
                            problem: p.problem_title ?? p.label,
                          })}
                          variant="ghost"
                          size="icon"
                          className="h-7 w-7"
                          disabled={index === 0 || reorder.isPending}
                          onClick={() => move(index, -1)}
                        >
                          <ArrowUp className="h-3.5 w-3.5" />
                        </Button>
                        <Button
                          aria-label={t('admin.contestProblems.moveDown', {
                            problem: p.problem_title ?? p.label,
                          })}
                          variant="ghost"
                          size="icon"
                          className="h-7 w-7"
                          disabled={
                            index === contestProblems.length - 1 ||
                            reorder.isPending
                          }
                          onClick={() => move(index, 1)}
                        >
                          <ArrowDown className="h-3.5 w-3.5" />
                        </Button>
                        <Button
                          aria-label={t('markdown.preview')}
                          variant="ghost"
                          size="icon"
                          className="h-7 w-7"
                          onClick={() => setPreviewProblemId(p.problem_id)}
                        >
                          <Eye className="h-3.5 w-3.5" />
                        </Button>
                        <Button
                          aria-label={t('admin.configure')}
                          variant="ghost"
                          size="icon"
                          className="h-7 w-7"
                          onClick={() => {
                            setConfigProblemId(p.problem_id);
                            setConfigCPOpen(true);
                          }}
                        >
                          <Settings className="h-3.5 w-3.5" />
                        </Button>
                        <Button
                          aria-label={t('common.remove')}
                          variant="ghost"
                          size="icon"
                          className="h-7 w-7 text-destructive hover:text-destructive"
                          onClick={() => handleRemove(p)}
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </Button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        {!isLoading && contestProblems.length > 0 && !labelsInOrder && (
          <div className="flex items-center justify-between gap-3 text-xs text-muted-foreground">
            {t('admin.contestProblems.outOfOrder')}
            <Button
              variant="outline"
              size="sm"
              className="h-7 text-xs"
              disabled={reorder.isPending}
              onClick={relabel}
            >
              {t('admin.contestProblems.relabel')}
            </Button>
          </div>
        )}

        <Separator />

        <div className="space-y-2 min-h-0 flex flex-col">
          <Label className="text-sm font-medium">
            {t('admin.availableProblems')}
          </Label>
          <div className="relative">
            <Search
              className="pointer-events-none absolute top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground"
              style={{ insetInlineStart: '0.625rem' }}
            />
            <Input
              aria-label={t('problems.searchPlaceholder')}
              placeholder={t('problems.searchPlaceholder')}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              className="h-8 text-sm"
              style={{ paddingInlineStart: '2rem' }}
            />
          </div>

          {errorMsg && <p className="text-sm text-destructive">{errorMsg}</p>}

          <div className="overflow-y-auto max-h-64 rounded-md border">
            {failed ? (
              <QueryErrorState
                state={failed}
                failure={t('admin.contestProblemsLoadFailed')}
              />
            ) : isLoading ? (
              <div className="py-8 text-center text-muted-foreground">
                {t('common.loading')}
              </div>
            ) : filteredProblems.length === 0 ? (
              <div className="py-8 text-center text-sm text-muted-foreground">
                {t('problems.empty')}
              </div>
            ) : (
              <table className="w-full text-sm">
                <tbody>
                  {filteredProblems.map((p: ProblemSummary) => {
                    const isAdded = addedProblemIds.has(p.id);
                    const contestProblem = contestProblems.find(
                      (cp: ContestProblem) => cp.problem_id === p.id,
                    );
                    return (
                      <tr
                        key={p.id}
                        className={`border-b last:border-0 ${isAdded ? 'opacity-50' : 'hover:bg-muted/30'}`}
                      >
                        <td className="px-3 py-2 text-muted-foreground w-12">
                          #{p.id}
                        </td>
                        <td className="px-3 py-2">
                          <button
                            type="button"
                            className={`text-left hover:underline ${isAdded ? 'text-muted-foreground' : 'font-medium'}`}
                            onClick={() => setPreviewProblemId(p.id)}
                          >
                            {p.title}
                          </button>
                        </td>
                        <td className="px-3 py-2 text-right w-24">
                          {isAdded ? (
                            <Badge variant="secondary" className="text-xs">
                              <Check className="h-3 w-3 mr-1" />
                              {contestProblem?.label}
                            </Badge>
                          ) : (
                            <Button
                              variant="outline"
                              size="sm"
                              className="h-7 text-xs"
                              disabled={addingId === p.id}
                              onClick={() => handleAdd(p.id)}
                            >
                              <Plus className="h-3 w-3 mr-1" />
                              {addingId === p.id
                                ? t('admin.adding')
                                : t('admin.addProblem')}
                            </Button>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}
            {!failed && !isLoading && moreProblems > 0 && (
              <p className="px-3 py-2 text-xs text-muted-foreground">
                {t('admin.contestProblems.more', { count: moreProblems })}
              </p>
            )}
          </div>
        </div>

        {previewProblemId !== null && (
          <ProblemPreviewDialog
            problemId={previewProblemId}
            open={previewProblemId !== null}
            onOpenChange={(v) => {
              if (!v) setPreviewProblemId(null);
            }}
          />
        )}
        {configProblemId !== null && (
          <ResourceConfigDialog
            scope={{
              scope: 'contest_problem',
              contestId: contest.id,
              problemId: configProblemId,
            }}
            resourceLabel={
              contestProblems.find(
                (p: ContestProblem) => p.problem_id === configProblemId,
              )?.problem_title ??
              t('admin.problemFallbackLabel', { id: configProblemId })
            }
            contestType={contest.contest_type}
            open={configCPOpen}
            onOpenChange={(next) => {
              setConfigCPOpen(next);
              if (!next) refetchContestProblems();
            }}
          />
        )}
        {confirmDialog}
      </DialogContent>
    </Dialog>
  );
}

// -- Column hook --

function useContestColumns({
  actionsFor,
}: {
  actionsFor: (contest: ContestSummary) => ContestAction[];
}): DataTableColumn<ContestSummary>[] {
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
          to={`/contests/${row.original.id}`}
          className="block max-w-56 truncate font-medium hover:text-primary hover:underline lg:max-w-80"
          title={row.original.title}
        >
          {row.original.title}
        </Link>
      ),
    },
    {
      id: 'status',
      header: t('contests.status'),
      size: 110,
      cell: ({ row }) => {
        const { label, variant } = getContestStatus(row.original, t);
        return <Badge variant={variant}>{label}</Badge>;
      },
    },
    {
      id: 'contest_type',
      header: t('admin.field.contestType'),
      size: 120,
      cell: ({ row }) =>
        row.original.contest_type ? (
          <Badge variant="outline">
            {label('contestType', row.original.contest_type)}
          </Badge>
        ) : (
          <span className="text-destructive">
            {t('admin.field.contestTypeMissing')}
          </span>
        ),
    },
    {
      id: 'visibility',
      header: '',
      size: 40,
      cell: ({ row }) =>
        row.original.is_public ? (
          <Eye className="h-3.5 w-3.5 text-muted-foreground" />
        ) : (
          <EyeOff className="h-3.5 w-3.5 text-muted-foreground" />
        ),
    },
    {
      accessorKey: 'start_time',
      header: t('contests.startTime'),
      size: 180,
      sortKey: 'start_time',
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          <Timestamp value={row.original.start_time} />
        </span>
      ),
    },
    {
      accessorKey: 'end_time',
      header: t('contests.endTime'),
      size: 180,
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          <Timestamp value={row.original.timeline.ends_at} />
        </span>
      ),
    },
    {
      id: 'actions',
      pinEnd: true,
      header: '',
      size: 50,
      cell: ({ row }) => (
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
            {actionsFor(row.original).map((action) => (
              <Fragment key={action.id}>
                {action.destructive && <DropdownMenuSeparator />}
                <DropdownMenuItem
                  className={
                    action.destructive
                      ? 'text-destructive focus:text-destructive'
                      : undefined
                  }
                  onClick={action.run}
                >
                  <action.icon className="h-4 w-4" />
                  {action.label}
                </DropdownMenuItem>
                {action.id === 'settings' && (
                  // Pages a plugin adds for running the contest.
                  <ContestSlotProvider contestId={row.original.id}>
                    <Slot
                      name="contest.admin.menu"
                      slotProps={{ variant: 'menu' }}
                    />
                  </ContestSlotProvider>
                )}
              </Fragment>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      ),
    },
  ];
}

// -- Contest deletion --

/**
 * Ask to delete a contest and delete it once confirmed. Returns the function
 * that asks and the confirm dialog to render.
 */
export function useDeleteContestConfirm(): [
  (contest: { id: number; title: string }, onDeleted?: () => void) => void,
  ReactNode,
] {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const [confirm, confirmDialog] = useConfirmDialog();

  const confirmDelete = (
    contest: { id: number; title: string },
    onDeleted?: () => void,
  ) =>
    confirm({
      title: t('admin.deleteContestTitle', { title: contest.title }),
      description: t('admin.deleteContestDesc'),
      confirmLabel: t('admin.delete'),
      destructive: true,
      failureMessage: t('toast.contest.deleteError'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE('/contests/{id}', {
          params: { path: { id: contest.id } },
        });
        if (error) throw error;
        toast.success(t('toast.contest.deleted'));
        void announceChange('contest-list');
        onDeleted?.();
      },
    });

  return [confirmDelete, confirmDialog];
}

/** Deletes the contests picked in the list, after saying how many. */
function BulkDeleteContests({
  selected,
  nameOf,
  onDone,
}: {
  selected: ReadonlySet<number>;
  nameOf: (id: number) => string;
  onDone: (deleted: number[]) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const [confirm, confirmDialog] = useConfirmDialog();
  const ids = [...selected];
  const count = ids.length;
  return (
    <>
      <Button
        variant="outline"
        className="h-8 gap-1 text-destructive hover:text-destructive"
        onClick={() =>
          confirm({
            title: t('admin.bulk.deleteContestsTitle', { count }),
            description: t('admin.bulk.deleteContestsDesc'),
            confirmLabel: t('admin.bulk.deleteContestsAction', { count }),
            destructive: true,
            failureMessage: t('toast.contest.deleteError'),
            onConfirm: async () => {
              // Refreshed however the request ended, a dropped one included:
              // one the server failed partway may have changed records before
              // it stopped.
              const { data, error } = await apiClient
                .DELETE('/contests/bulk', { body: { contest_ids: ids } })
                .finally(() => announceChange('contest-list'));
              if (error) throw error;
              if (data.done.length > 0) {
                toast.success(
                  t('admin.bulk.contestsDeleted', { count: data.done.length }),
                );
              }
              if (data.refused.length > 0) {
                toast.warning(
                  t('admin.bulk.kept', {
                    count: data.refused.length,
                    names: keptLine(
                      keptRecords(data, nameOf, (code) =>
                        code === 'NOT_FOUND'
                          ? t('admin.bulk.reason.gone')
                          : t('admin.bulk.reason.refused'),
                      ),
                      (k) =>
                        t('admin.bulk.keptItem', {
                          name: k.name,
                          reason: k.reason,
                        }),
                      format.list,
                      (count) => t('admin.bulk.keptMore', { count }),
                    ),
                  }),
                );
              }
              onDone(data.done);
            },
          })
        }
      >
        <Trash2 className="h-3.5 w-3.5" />
        {t('admin.delete')}
      </Button>
      {confirmDialog}
    </>
  );
}

// -- Contests Tab --

export function AdminContestsTab() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const table = useTableSearchParams({
    defaultSortBy: 'created_at',
    defaultSortOrder: 'desc',
  });

  const { user } = useAuth();
  const canCreate = !!user?.permissions.includes(CONTEST_CREATE);
  const canDelete = !!user?.permissions.includes(CONTEST_DELETE);
  const [createOpen, setCreateOpen] = useState(false);
  const actions = useContestActions();

  function handleCreateContest() {
    setCreateOpen(true);
  }

  const [searchParams, setSearchParams] = useSearchParams();
  const phase = phaseOf(searchParams.get('phase'));
  const setPhase = (next: PhaseFilter) => {
    const params = new URLSearchParams(searchParams);
    params.delete('page');
    if (next === 'all') params.delete('phase');
    else params.set('phase', next);
    setSearchParams(params, { replace: true });
  };
  const contestType = searchParams.get('type') ?? ALL_TYPES;
  const setContestType = (next: string) => {
    const params = new URLSearchParams(searchParams);
    params.delete('page');
    if (next === ALL_TYPES) params.delete('type');
    else params.set('type', next);
    setSearchParams(params, { replace: true });
  };
  const registries = useRegistries();
  const identifierLabel = useIdentifierLabel();
  const typeOptions = (ids: readonly string[] | undefined) => [
    { value: ALL_TYPES, label: t('contests.filter.allTypes') },
    ...[
      ...new Set([
        ...(ids ?? []),
        ...(contestType === ALL_TYPES ? [] : [contestType]),
      ]),
    ]
      .sort()
      .map((id) => ({ value: id, label: identifierLabel('contestType', id) })),
  ];
  const [selected, setSelected] = useSelection<number>([
    phase,
    contestType,
    searchParams.get('query'),
  ]);
  const contestsQueryKey = ['admin-contests', phase, contestType] as const;
  const nameOf = (id: number) => {
    for (const [, page] of queryClient.getQueriesData<{
      data: ContestSummary[];
    }>({ queryKey: contestsQueryKey })) {
      const found = page?.data.find((c) => c.id === id);
      if (found) return found.title;
    }
    return `#${id}`;
  };

  const columns = useContestColumns({ actionsFor: actions.actionsFor });

  return (
    <>
      <DataTable
        columns={columns}
        queryKey={contestsQueryKey}
        fetchFn={(api, params) =>
          fetchContests(api, {
            ...params,
            phase: phase === 'all' ? undefined : phase,
            contestType: contestType === ALL_TYPES ? undefined : contestType,
          })
        }
        searchable
        searchPlaceholder={t('contests.searchPlaceholder')}
        defaultPerPage={20}
        defaultSortBy="created_at"
        defaultSortOrder="desc"
        emptyMessage={t('admin.noContests')}
        state={table.state}
        onPageChange={table.setPage}
        onSearchChange={table.setSearch}
        onSortChange={table.setSort}
        toolbar={
          <>
            <FilterDropdown
              icon={<CalendarClock className="h-4 w-4" />}
              value={phase}
              options={PHASES.map((p) => ({
                value: p,
                label: t(PHASE_LABELS[p]),
              }))}
              onChange={(next) => setPhase(phaseOf(next))}
            />
            <FilterDropdown
              icon={<Shapes className="h-4 w-4" />}
              value={contestType}
              options={typeOptions(registries.data?.contest_types)}
              onChange={setContestType}
            />
          </>
        }
        filtersActive={phase !== 'all' || contestType !== ALL_TYPES}
        onClearFilters={() => {
          const params = new URLSearchParams(searchParams);
          for (const key of ['phase', 'type', 'page']) params.delete(key);
          setSearchParams(params, { replace: true });
        }}
        actions={
          canCreate && (
            <Button size="sm" onClick={handleCreateContest}>
              <Plus className="h-4 w-4" />
              {t('admin.createContest')}
            </Button>
          )
        }
        // Deleting is all a selection is for.
        selection={
          canDelete
            ? {
                getRowId: (row) => row.id,
                selected,
                onSelectedChange: (next) => setSelected(next as Set<number>),
              }
            : undefined
        }
        rowLabel={(row) => row.title}
        bulkActions={
          <BulkDeleteContests
            selected={selected}
            nameOf={nameOf}
            onDone={(ids) =>
              setSelected((prev) => {
                const next = new Set(prev);
                for (const id of ids) next.delete(id);
                return next;
              })
            }
          />
        }
      />
      <CreateContestDialog open={createOpen} onOpenChange={setCreateOpen} />
      {actions.dialogs}
    </>
  );
}
