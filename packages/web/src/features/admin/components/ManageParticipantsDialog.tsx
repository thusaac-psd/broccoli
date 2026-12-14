import {
  type ApiClient,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import {
  type ContestSummary,
  DisqualifiedBadge,
  type ParticipantDisqualification,
} from '@broccoli/web-sdk/contest';
import {
  isAlreadyDone,
  useDebouncedValue,
  useIdempotentRequest,
  useQueryState,
} from '@broccoli/web-sdk/hooks';
import {
  formatList,
  useFormat,
  useIdentifierLabel,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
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
  DropdownMenuTrigger,
  FilterDropdown,
  Input,
  Label,
  PaginatedList,
  Popover,
  PopoverContent,
  PopoverTrigger,
  QueryErrorState,
  QueryView,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Textarea,
  Timestamp,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { cn, downloadCsv } from '@broccoli/web-sdk/utils';
import {
  keepPreviousData,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query';
import {
  Armchair,
  ArrowLeft,
  Ban,
  ChevronDown,
  Clock,
  Download,
  Eraser,
  FileSpreadsheet,
  History,
  ImagePlus,
  ListChecks,
  Loader2,
  MapPin,
  Pencil,
  Search,
  Undo2,
  Upload,
  UserMinus,
  UserPlus,
  Users,
  UsersRound,
  X,
} from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { toast } from 'sonner';

import {
  BatchHistoryTab,
  BulkActionDialog,
  type BulkKind,
  SelectFromListDialog,
  UndoBatchDialog,
} from '@/features/admin/components/ParticipantBatch';
import {
  AdjustTimeDialog,
  type ParticipantTime,
  ParticipantTimeCell,
  TimeLogTab,
} from '@/features/admin/components/ParticipantTime';
import {
  PicturesTab,
  TeamPicturesCell,
} from '@/features/admin/components/TeamPictures';
import type { BatchTargets } from '@/features/admin/participant-batch';
import {
  BulkUsersError,
  bulkUsersProblem,
  type EnrollmentRoster,
  joinMembers,
  normalizeBulkUsers,
  notFoundRows,
  type ParsedBulkUser,
  parseEnrollmentRoster,
  parseSeatPlan,
  PROFILE_FIELDS,
  PROFILE_MAX_CHARS,
  type ProfileField,
  type RosterEntry,
  type RosterRename,
  rosterRenames,
  seatsToAssign,
  splitMembers,
} from '@/features/user-management/lib/bulk-users';
import { downloadUserCredentials } from '@/features/user-management/lib/user-credentials';
import type { ManagedUserRow } from '@/features/user-management/types';
import { toastUnsettled, unsettledMessage } from '@/lib/idempotency-feedback';
import { readUtf8File } from '@/lib/utf8';

// -- Types --

type UserPreviewItem = ManagedUserRow;

type ParticipantItem = {
  user_id: number;
  username: string;
  display_name: string;
  is_deleted: boolean;
  registered_at: string;
  room?: string | null;
  seat?: string | null;
  /** The team's members, in order; empty when none are listed. */
  members?: string[];
  /** The team's profile: where it comes from, its short name, how to say it. */
  organization?: string | null;
  short_name?: string | null;
  pronunciation?: string | null;
  /** The content hashes of the team's school logo and photo. */
  logo_hash?: string | null;
  photo_hash?: string | null;
  /** Set while organizers have them disqualified. */
  disqualification?: ParticipantDisqualification | null;
};

type ParticipantIdentity = Pick<
  ParticipantItem,
  'user_id' | 'username' | 'display_name'
>;

// -- Helpers --

async function fetchParticipants(apiClient: ApiClient, contestId: number) {
  const { data, error } = await apiClient.GET('/contests/{id}/participants', {
    params: { path: { id: contestId } },
  });
  if (error) throw error;
  return data;
}

/** How many users the add tab lists at once: typing narrows the rest. */
const ADDABLE_PAGE = 50;

/** The users `contest` does not have yet, found by name or id. */
async function fetchAddableUsers(
  apiClient: ApiClient,
  contestId: number,
  search: string,
) {
  const { data, error } = await apiClient.GET('/users', {
    params: {
      query: {
        not_in_contest: contestId,
        search: search || undefined,
        sort_by: 'username',
        sort_order: 'asc',
        per_page: ADDABLE_PAGE,
      },
    },
  });
  if (error) throw error;
  return data;
}

/** The users named in `usernames`, asked for a page's worth at a time. */
async function fetchUsersNamed(apiClient: ApiClient, usernames: string[]) {
  const pages = [];
  for (let at = 0; at < usernames.length; at += ADDABLE_PAGE) {
    const names = usernames.slice(at, at + ADDABLE_PAGE);
    const { data, error } = await apiClient.GET('/users', {
      params: {
        query: { usernames: names.join(','), per_page: names.length },
      },
    });
    if (error) throw error;
    pages.push(...data.data);
  }
  return pages;
}

// -- Enrolled Participants Tab --

type RosterItem = ParticipantItem & { time?: ParticipantTime | null };
/** The roster's yes-or-no filters, as its endpoint and a batch take them. */
type RosterFilters = Partial<
  Record<'seated' | 'time_adjusted' | 'disqualified' | 'has_members', boolean>
>;

/** The roster's yes-or-no filters, in the order the filter row shows them. */
const ROSTER_FILTERS = [
  'seated',
  'time_adjusted',
  'disqualified',
  'has_members',
] as const satisfies readonly (keyof RosterFilters)[];

const ROSTER_FILTER_ICONS = {
  seated: Armchair,
  time_adjusted: Clock,
  disqualified: Ban,
  has_members: UsersRound,
} as const;

/** A filter's value in its dropdown: unset, or the yes or no it asks for. */
function filterValue(value: boolean | null | undefined) {
  return value == null ? 'any' : value ? 'yes' : 'no';
}

async function fetchRoster(
  apiClient: ApiClient,
  contestId: number,
  params: {
    page: number;
    per_page: number;
    search?: string;
    sort_by?: string;
    sort_order?: 'asc' | 'desc';
  } & RosterFilters,
) {
  const { data, error } = await apiClient.GET(
    '/contests/{id}/participants/roster',
    { params: { path: { id: contestId }, query: params } },
  );
  if (error) throw error;
  return data;
}

function EnrolledTab({
  contest,
  participants,
  toolbar,
}: {
  contest: ContestSummary;
  /** Everyone enrolled, to pick from a pasted list. */
  participants: ParticipantItem[];
  toolbar: React.ReactNode;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  // Under the contest's participants, so whatever changes them (a seat, a
  // seat plan, an enrollment) refreshes the roster.
  const rosterKey = ['contest-participants', contest.id, 'roster'] as const;
  // Rows picked for a change to many contestants' time, kept across pages.
  const [selected, setSelected] = useState<Map<number, RosterItem>>(
    () => new Map(),
  );
  const [adjusting, setAdjusting] = useState<RosterItem[] | null>(null);
  const [filters, setFilters] = useState<RosterFilters>({});
  const filtersKey = JSON.stringify(filters);
  // What the roster's search matches, so the selection can take every match.
  const [matching, setMatching] = useState({ search: '', total: 0 });
  const [allMatching, setAllMatching] = useState(false);
  const [bulk, setBulk] = useState<BulkKind | null>(null);
  const [undoing, setUndoing] = useState<number | null>(null);
  // The batch just applied, offered for undo above the list.
  const [lastBatch, setLastBatch] = useState<{
    id: number;
    count: number;
  } | null>(null);
  const [pickingList, setPickingList] = useState(false);
  // The contestants the bulk bar acts on: every match, or the rows picked.
  const targets: BatchTargets = allMatching
    ? { by: 'search', search: matching.search, ...filters }
    : { by: 'user_ids', user_ids: [...selected.keys()] };
  // Every match of one search is not every match of the next.
  useEffect(() => setAllMatching(false), [matching.search, filtersKey]);
  const clearSelection = () => {
    setSelected(new Map());
    setAllMatching(false);
  };

  const refresh = () => {
    void queryClient.invalidateQueries({
      queryKey: ['contest-participants', contest.id],
    });
  };

  /** The roster rows on the pages already fetched, by user id. */
  const rosterRows = () => {
    const rows = new Map<number, RosterItem>();
    for (const [, page] of queryClient.getQueriesData<{ data: RosterItem[] }>({
      queryKey: rosterKey,
    }))
      for (const row of page?.data ?? []) rows.set(row.user_id, row);
    return rows;
  };

  function handleRemove(userId: number, username: string) {
    confirm({
      title: t('admin.participants.removeConfirm', { username }),
      confirmLabel: t('admin.participants.remove'),
      destructive: true,
      failureMessage: t('toast.participant.removeError'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE(
          '/contests/{id}/participants/{user_id}',
          { params: { path: { id: contest.id, user_id: userId } } },
        );
        if (error) throw error;
        toast.success(t('toast.participant.removed'));
        refresh();
      },
    });
  }

  const columns: DataTableColumn<RosterItem>[] = [
    {
      accessorKey: 'user_id',
      header: '#',
      size: 56,
      cell: ({ row }) => (
        <span className="tabular-nums text-muted-foreground">
          {row.original.user_id}
        </span>
      ),
    },
    {
      accessorKey: 'username',
      header: t('auth.username'),
      sortKey: 'username',
      size: 144,
      cell: ({ row }) =>
        row.original.is_deleted ? (
          <span className="block truncate text-muted-foreground italic">
            {t('users.deletedUser')}
          </span>
        ) : (
          <span className="flex min-w-0 items-center gap-2">
            <span
              className="truncate font-medium"
              title={row.original.username}
            >
              {row.original.username}
            </span>
            {row.original.disqualification && (
              <DisqualifiedBadge
                disqualification={row.original.disqualification}
              />
            )}
          </span>
        ),
    },
    {
      accessorKey: 'display_name',
      header: t('admin.participants.nameAndSchool'),
      size: 272,
      // The team's pictures, its name, and under it where it comes from:
      // one column, so the roster fits a laptop without scrolling sideways.
      cell: ({ row }) => (
        <div className="flex min-w-0 items-center gap-2">
          {row.original.is_deleted ? null : (
            <TeamPicturesCell contestId={contest.id} team={row.original} />
          )}
          <div className="min-w-0 flex-1">
            <span
              className="block truncate text-muted-foreground"
              title={
                row.original.is_deleted ? undefined : row.original.display_name
              }
            >
              {row.original.is_deleted ? '—' : row.original.display_name}
            </span>
            {row.original.is_deleted ? null : (
              <ProfileCell contestId={contest.id} participant={row.original} />
            )}
          </div>
        </div>
      ),
    },
    {
      id: 'seat',
      header: t('admin.participants.seat'),
      size: 120,
      cell: ({ row }) => (
        <SeatCell contestId={contest.id} participant={row.original} />
      ),
    },
    {
      id: 'members',
      header: t('admin.participants.members'),
      size: 136,
      cell: ({ row }) => (
        <MembersCell contestId={contest.id} participant={row.original} />
      ),
    },
    {
      id: 'time',
      header: t('admin.participants.time.column'),
      sortKey: 'extra_seconds',
      size: 92,
      cell: ({ row }) => (
        <ParticipantTimeCell
          participant={row.original}
          onAdjust={() => setAdjusting([row.original])}
        />
      ),
    },
    {
      accessorKey: 'registered_at',
      header: t('admin.participants.registeredAt'),
      sortKey: 'registered_at',
      size: 176,
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          <Timestamp value={row.original.registered_at} />
        </span>
      ),
    },
    {
      id: 'actions',
      header: '',
      size: 48,
      cell: ({ row }) => (
        <Button
          aria-label={t('admin.participants.remove')}
          variant="ghost"
          size="icon"
          className="h-7 w-7 text-destructive hover:text-destructive"
          onClick={() =>
            handleRemove(row.original.user_id, row.original.username)
          }
        >
          <UserMinus className="h-3.5 w-3.5" />
        </Button>
      ),
    },
  ];

  return (
    <>
      <DataTable
        columns={columns}
        queryKey={[...rosterKey, filtersKey]}
        fetchFn={async (api, params) => {
          const page = await fetchRoster(api, contest.id, {
            ...params,
            ...filters,
          });
          const search = params.search ?? '';
          setMatching({ search, total: page.pagination.total });
          // A picked row keeps the time it was picked with up to date.
          setSelected((prev) => {
            if (prev.size === 0) return prev;
            const next = new Map(prev);
            for (const row of page.data)
              if (next.has(row.user_id)) next.set(row.user_id, row);
            return next;
          });
          return page;
        }}
        selection={{
          getRowId: (row) => row.user_id,
          selected: new Set(selected.keys()),
          onSelectedChange: (ids) => {
            setAllMatching(false);
            setSelected((prev) => {
              const next = new Map<number, RosterItem>();
              for (const id of ids) {
                const row =
                  prev.get(Number(id)) ?? rosterRows().get(Number(id));
                if (row) next.set(Number(id), row);
              }
              return next;
            });
          },
        }}
        rowLabel={(row) => row.username}
        layout="fixed"
        bulkBar={
          selected.size > 0 || allMatching ? (
            <BulkActionBar
              selectedCount={selected.size}
              matchingCount={matching.total}
              allMatching={allMatching}
              onSelectAllMatching={() => setAllMatching(true)}
              onClear={clearSelection}
            >
              <Button
                size="sm"
                variant="outline"
                onClick={() => setBulk('move_room')}
              >
                <MapPin className="mr-1.5 h-3.5 w-3.5" />
                {t('admin.batch.action.move_room')}
              </Button>
              <Button
                size="sm"
                variant="outline"
                onClick={() => setBulk('clear_seats')}
              >
                <Eraser className="mr-1.5 h-3.5 w-3.5" />
                {t('admin.batch.action.clear_seats')}
              </Button>
              {!allMatching && (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => setAdjusting([...selected.values()])}
                >
                  <Clock className="mr-1.5 h-3.5 w-3.5" />
                  {t('admin.participants.time.adjustSelected')}
                </Button>
              )}
              <Button
                size="sm"
                variant="outline"
                className="text-destructive hover:text-destructive"
                onClick={() => setBulk('unenroll')}
              >
                <UserMinus className="mr-1.5 h-3.5 w-3.5" />
                {t('admin.batch.action.unenroll')}
              </Button>
            </BulkActionBar>
          ) : lastBatch ? (
            <div
              role="status"
              className="flex flex-wrap items-center gap-2 rounded-md border px-3 py-2 text-sm"
            >
              <span>
                {t('admin.batch.appliedToast', { count: lastBatch.count })}
              </span>
              <Button
                size="sm"
                variant="outline"
                className="ml-auto"
                onClick={() => setUndoing(lastBatch.id)}
              >
                <Undo2 className="mr-1.5 h-3.5 w-3.5" />
                {t('admin.batch.undo')}
              </Button>
              <Button
                size="icon"
                variant="ghost"
                className="h-8 w-8"
                aria-label={t('admin.batch.dismiss')}
                onClick={() => setLastBatch(null)}
              >
                <X className="h-3.5 w-3.5" />
              </Button>
            </div>
          ) : null
        }
        searchable
        searchPlaceholder={t('admin.participants.searchEnrolled')}
        toolbar={ROSTER_FILTERS.map((key) => {
          const Icon = ROSTER_FILTER_ICONS[key];
          return (
            <FilterDropdown
              key={key}
              icon={<Icon className="h-4 w-4" />}
              value={filterValue(filters[key])}
              options={(['any', 'yes', 'no'] as const).map((value) => ({
                value,
                label: t(`admin.participants.filter.${key}.${value}`),
              }))}
              onChange={(next) =>
                setFilters((prev) => ({
                  ...prev,
                  [key]: next === 'any' ? undefined : next === 'yes',
                }))
              }
            />
          );
        })}
        filtersActive={ROSTER_FILTERS.some((key) => filters[key] != null)}
        onClearFilters={() => setFilters({})}
        defaultPerPage={20}
        defaultSortBy="registered_at"
        defaultSortOrder="asc"
        emptyMessage={t('admin.participants.empty')}
        actions={
          <>
            <Button
              variant="outline"
              size="sm"
              onClick={() => setPickingList(true)}
            >
              <ListChecks className="h-4 w-4" />
              {t('admin.batch.selectFromList')}
            </Button>
            {toolbar}
          </>
        }
      />
      <AdjustTimeDialog
        contestId={contest.id}
        participants={adjusting ?? []}
        open={adjusting !== null}
        onOpenChange={(open) => {
          if (!open) setAdjusting(null);
        }}
        onDone={() => {
          setSelected(new Map());
          refresh();
        }}
      />
      <BulkActionDialog
        contestId={contest.id}
        targets={targets}
        kind={bulk}
        onClose={() => setBulk(null)}
        onApplied={(batchId, count) => {
          clearSelection();
          toast.success(t('admin.batch.appliedToast', { count }));
          setLastBatch(batchId === null ? null : { id: batchId, count });
        }}
      />
      <UndoBatchDialog
        contestId={contest.id}
        batchId={undoing}
        onClose={() => setUndoing(null)}
        onUndone={() => setLastBatch(null)}
      />
      <SelectFromListDialog
        open={pickingList}
        onOpenChange={setPickingList}
        participants={participants}
        onSelect={(picked) => {
          setAllMatching(false);
          setSelected(new Map(picked.map((p) => [p.user_id, p])));
        }}
      />
      {confirmDialog}
    </>
  );
}

/** "Hall B · B12", "Hall B", "B12", or null when neither is set. */
function seatLabel(room?: string | null, seat?: string | null) {
  if (room && seat) return `${room} · ${seat}`;
  return room || seat || null;
}

/**
 * A roster cell that edits its value in a popover anchored to it. The cell
 * itself is one line that never changes size, so opening, typing in or
 * saving the editor never moves the table's columns. Enter saves, Escape or
 * Cancel closes without saving.
 */
function CellEditor({
  value,
  placeholder,
  label,
  title,
  saveLabel,
  open,
  onOpenChange,
  saving,
  onSave,
  className,
  children,
}: {
  /** The value shown in the cell, or null to show `placeholder`. */
  value: string | null;
  placeholder: string;
  /** The cell's accessible name, such as "Edit where team_1 sits". */
  label: string;
  /** The editor's heading. */
  title: string;
  saveLabel: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  saving: boolean;
  onSave: () => void;
  className?: string;
  children: React.ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <PopoverTrigger asChild>
        <button
          type="button"
          aria-label={label}
          title={value ?? undefined}
          className={cn(
            'group/cell -mx-1.5 flex h-7 w-[calc(100%+0.75rem)] max-w-none items-center gap-1.5 rounded-md px-1.5 text-left transition-colors hover:bg-muted focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring data-[state=open]:bg-muted',
            className,
          )}
        >
          <span
            className={cn(
              'min-w-0 flex-1 truncate whitespace-nowrap',
              value === null && 'text-muted-foreground',
            )}
          >
            {value ?? placeholder}
          </span>
          <Pencil
            aria-hidden
            className="h-3 w-3 shrink-0 text-muted-foreground opacity-0 transition-opacity group-hover/cell:opacity-100 group-focus-visible/cell:opacity-100 group-data-[state=open]/cell:opacity-100"
          />
        </button>
      </PopoverTrigger>
      <PopoverContent align="start" className="w-80 p-0">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            onSave();
          }}
        >
          <div className="space-y-3 p-4">
            <p className="text-sm font-medium leading-none">{title}</p>
            {children}
          </div>
          <div className="flex justify-end gap-2 border-t bg-muted/40 px-4 py-2.5">
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => onOpenChange(false)}
            >
              {t('admin.participants.cancelSeat')}
            </Button>
            <Button type="submit" size="sm" disabled={saving}>
              {saving && (
                <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
              )}
              {saveLabel}
            </Button>
          </div>
        </form>
      </PopoverContent>
    </Popover>
  );
}

/** Where a participant sits: a room and a seat, edited in a popover. */
function SeatCell({
  contestId,
  participant,
}: {
  contestId: number;
  participant: ParticipantItem;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const formId = useId();
  const [editing, setEditing] = useState(false);
  const [room, setRoom] = useState(participant.room ?? '');
  const [seat, setSeat] = useState(participant.seat ?? '');
  const [saving, setSaving] = useState(false);

  const openChange = (next: boolean) => {
    if (next) {
      setRoom(participant.room ?? '');
      setSeat(participant.seat ?? '');
    }
    setEditing(next);
  };

  async function save() {
    setSaving(true);
    const { error } = await apiClient.PUT(
      '/contests/{id}/participants/{user_id}/seat',
      {
        params: { path: { id: contestId, user_id: participant.user_id } },
        body: { room, seat },
      },
    );
    setSaving(false);
    if (error) {
      toast.error(errorMessage(error, t('admin.participants.seatSaveError')));
      return;
    }
    setEditing(false);
    void queryClient.invalidateQueries({
      queryKey: ['contest-participants', contestId],
    });
  }

  const label = t('admin.participants.editSeat', {
    username: participant.username,
  });
  return (
    <CellEditor
      value={seatLabel(participant.room, participant.seat)}
      placeholder={t('admin.participants.setSeat')}
      label={label}
      title={label}
      saveLabel={t('admin.participants.saveSeat')}
      open={editing}
      onOpenChange={openChange}
      saving={saving}
      onSave={() => void save()}
    >
      <div className="grid grid-cols-[3fr_2fr] gap-2">
        <div className="space-y-1.5">
          <Label htmlFor={`${formId}-room`} className="text-xs">
            {t('admin.participants.room')}
          </Label>
          <Input
            id={`${formId}-room`}
            autoFocus
            value={room}
            onChange={(e) => setRoom(e.target.value)}
            maxLength={64}
            className="h-8"
          />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor={`${formId}-seat`} className="text-xs">
            {t('admin.participants.seat')}
          </Label>
          <Input
            id={`${formId}-seat`}
            value={seat}
            onChange={(e) => setSeat(e.target.value)}
            maxLength={64}
            className="h-8"
          />
        </div>
      </div>
    </CellEditor>
  );
}

/**
 * Who a team's account stands for, edited in a popover as one field of names
 * separated as a roster's `members` cell separates them.
 */
function MembersCell({
  contestId,
  participant,
}: {
  contestId: number;
  participant: ParticipantItem;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const format = useFormat();
  const formId = useId();
  const members = participant.members ?? [];
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState('');
  const [saving, setSaving] = useState(false);

  const openChange = (next: boolean) => {
    if (next) setText(joinMembers(members));
    setEditing(next);
  };

  async function save() {
    setSaving(true);
    const { error } = await apiClient.PUT(
      '/contests/{id}/participants/{user_id}/members',
      {
        params: { path: { id: contestId, user_id: participant.user_id } },
        body: { members: splitMembers(text) },
      },
    );
    setSaving(false);
    if (error) {
      toast.error(
        errorMessage(error, t('admin.participants.membersSaveError')),
      );
      return;
    }
    setEditing(false);
    void queryClient.invalidateQueries({
      queryKey: ['contest-participants', contestId],
    });
  }

  const label = t('admin.participants.editMembers', {
    username: participant.username,
  });
  return (
    <CellEditor
      value={members.length > 0 ? format.list(members) : null}
      placeholder={t('admin.participants.setMembers')}
      label={label}
      title={label}
      saveLabel={t('admin.participants.saveMembers')}
      open={editing}
      onOpenChange={openChange}
      saving={saving}
      onSave={() => void save()}
    >
      <div className="space-y-1.5">
        <Label htmlFor={`${formId}-members`} className="text-xs">
          {t('admin.participants.members')}
        </Label>
        <Input
          id={`${formId}-members`}
          autoFocus
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder={t('admin.participants.membersPlaceholder')}
          className="h-8"
        />
      </div>
    </CellEditor>
  );
}

/**
 * Where a team comes from, its short name and how to say it, edited in a
 * popover; the cell shows the school with the short name beside it.
 */
function ProfileCell({
  contestId,
  participant,
}: {
  contestId: number;
  participant: ParticipantItem;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const formId = useId();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<Record<ProfileField, string>>({
    organization: '',
    short_name: '',
    pronunciation: '',
  });
  const [saving, setSaving] = useState(false);

  const openChange = (next: boolean) => {
    if (next) {
      setDraft({
        organization: participant.organization ?? '',
        short_name: participant.short_name ?? '',
        pronunciation: participant.pronunciation ?? '',
      });
    }
    setEditing(next);
  };

  async function save() {
    setSaving(true);
    const { error } = await apiClient.PUT(
      '/contests/{id}/participants/{user_id}/profile',
      {
        params: { path: { id: contestId, user_id: participant.user_id } },
        body: draft,
      },
    );
    setSaving(false);
    if (error) {
      toast.error(
        errorMessage(error, t('admin.participants.profileSaveError')),
      );
      return;
    }
    setEditing(false);
    void queryClient.invalidateQueries({
      queryKey: ['contest-participants', contestId],
    });
  }

  const { organization, short_name: shortName } = participant;
  const shown =
    organization && shortName
      ? t('admin.participants.profileValue', { organization, shortName })
      : (organization ?? shortName ?? null);
  const label = t('admin.participants.editProfile', {
    username: participant.username,
  });
  const labels: Record<ProfileField, string> = {
    organization: t('admin.participants.organization'),
    short_name: t('admin.participants.shortName'),
    pronunciation: t('admin.participants.pronunciation'),
  };
  return (
    <CellEditor
      value={shown}
      placeholder={t('admin.participants.setProfile')}
      label={label}
      title={label}
      saveLabel={t('admin.participants.saveProfile')}
      className="h-6 text-xs"
      open={editing}
      onOpenChange={openChange}
      saving={saving}
      onSave={() => void save()}
    >
      <div className="space-y-2">
        {PROFILE_FIELDS.map((field, index) => (
          <div key={field} className="space-y-1.5">
            <Label htmlFor={`${formId}-${field}`} className="text-xs">
              {labels[field]}
            </Label>
            <Input
              id={`${formId}-${field}`}
              autoFocus={index === 0}
              value={draft[field]}
              maxLength={PROFILE_MAX_CHARS[field]}
              onChange={(e) =>
                setDraft((d) => ({ ...d, [field]: e.target.value }))
              }
              className="h-8"
            />
          </div>
        ))}
      </div>
    </CellEditor>
  );
}

// -- Add Participants Tab --

function AddParticipantsTab({ contest }: { contest: ContestSummary }) {
  const { t, locale } = useTranslation();
  const label = useIdentifierLabel();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const sendIdempotent = useIdempotentRequest();
  const [search, setSearch] = useState('');
  const [addingId, setAddingId] = useState<number | null>(null);

  const debouncedSearch = useDebouncedValue(search.trim(), 250);
  const usersQuery = useQuery({
    // Under the contest's participants, so whatever changes them refreshes
    // who is left to add.
    queryKey: ['contest-participants', contest.id, 'addable', debouncedSearch],
    queryFn: () => fetchAddableUsers(apiClient, contest.id, debouncedSearch),
    placeholderData: keepPreviousData,
  });
  const usersState = useQueryState(usersQuery);
  const filteredUsers = usersQuery.data?.data ?? [];
  const matching = usersQuery.data?.pagination.total ?? 0;

  async function handleAdd(userId: number) {
    setAddingId(userId);
    const body = { user_id: userId };
    const { error } = await sendIdempotent(
      { contestId: contest.id, body },
      (key) =>
        apiClient.POST('/contests/{id}/participants', {
          headers: { 'Idempotency-Key': key },
          params: { path: { id: contest.id } },
          body,
        }),
    );
    setAddingId(null);
    if (
      toastUnsettled(error, t, {
        refetch: () =>
          queryClient.invalidateQueries({
            queryKey: ['contest-participants', contest.id],
          }),
      })
    ) {
      return;
    }
    if (error && !isAlreadyDone(error)) {
      toast.error(errorMessage(error, t('toast.participant.addError')));
    } else {
      toast.success(t('toast.participant.added'));
      queryClient.invalidateQueries({
        queryKey: ['contest-participants', contest.id],
      });
    }
  }

  return (
    <div className="space-y-3">
      <div className="flex items-center gap-2">
        <div className="relative flex-1">
          <Search
            className="pointer-events-none absolute top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground"
            style={{ insetInlineStart: '0.625rem' }}
          />
          <Input
            aria-label={t('admin.participants.searchUsers')}
            placeholder={t('admin.participants.searchUsers')}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            className="h-8 text-sm"
            style={{ paddingInlineStart: '2rem' }}
          />
        </div>
        <Badge variant="secondary" className="text-xs whitespace-nowrap">
          {t('admin.participants.unenrolledCount', {
            count: String(matching),
          })}
        </Badge>
      </div>

      <div className="overflow-y-auto max-h-[420px] rounded-md border">
        {usersState.status === 'error' ? (
          <QueryErrorState
            state={usersState}
            failure={t('admin.participants.usersLoadFailed')}
          />
        ) : usersState.status === 'loading' ? (
          <div className="py-8 text-center text-muted-foreground">
            {t('admin.loading')}
          </div>
        ) : filteredUsers.length === 0 ? (
          <div className="py-8 text-center text-sm text-muted-foreground">
            {debouncedSearch === ''
              ? t('admin.participants.allEnrolled')
              : t('admin.participants.noSearchResults')}
          </div>
        ) : (
          <table className="w-full text-sm">
            <thead>
              <tr className={TABLE_HEAD_ROW}>
                <th className={cn(TABLE_HEAD_CELL, 'w-16')}>#</th>
                <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
                <th className={TABLE_HEAD_CELL}>{t('auth.displayName')}</th>
                <th className={TABLE_HEAD_CELL}>{t('admin.field.role')}</th>
                <th className={cn(TABLE_HEAD_CELL, 'text-right w-20')} />
              </tr>
            </thead>
            <tbody>
              {filteredUsers.map((u) => (
                <tr
                  key={u.id}
                  className="border-b last:border-0 hover:bg-muted/30"
                >
                  <td className="px-3 py-2 text-muted-foreground">{u.id}</td>
                  <td className="px-3 py-2 font-medium">{u.username}</td>
                  <td className="px-3 py-2">{u.display_name}</td>
                  <td className="px-3 py-2 text-muted-foreground">
                    {formatList(
                      u.roles.map((r) => label('role', r)),
                      locale,
                    )}
                  </td>
                  <td className="px-3 py-2 text-right">
                    <Button
                      variant="outline"
                      size="sm"
                      className="h-7 text-xs"
                      disabled={addingId === u.id}
                      onClick={() => handleAdd(u.id)}
                    >
                      <UserPlus className="h-3 w-3 mr-1" />
                      {addingId === u.id
                        ? t('admin.adding')
                        : t('admin.participants.add')}
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
      {matching > filteredUsers.length && (
        <p className="text-xs text-muted-foreground">
          {t('admin.participants.narrow', {
            shown: String(filteredUsers.length),
            count: String(matching),
          })}
        </p>
      )}
    </div>
  );
}

// -- Bulk Import Tab --

function PreviewUserTable({
  title,
  users,
}: {
  title: string;
  users: UserPreviewItem[];
}) {
  const { t, locale } = useTranslation();
  const label = useIdentifierLabel();
  if (users.length === 0) return null;
  return (
    <div className="rounded-md border overflow-hidden">
      <div className="px-3 py-2 border-b bg-muted/40 text-sm font-medium">
        {title}
      </div>
      <div className="max-h-60 overflow-y-auto">
        <table className="w-full text-sm">
          <thead>
            <tr className={TABLE_HEAD_ROW}>
              <th className={TABLE_HEAD_CELL}>#</th>
              <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
              <th className={TABLE_HEAD_CELL}>{t('auth.displayName')}</th>
              <th className={TABLE_HEAD_CELL}>{t('admin.field.role')}</th>
            </tr>
          </thead>
          <tbody>
            {users.map((user) => (
              <tr
                key={`${title}-${user.id}-${user.username}`}
                className="border-b last:border-0"
              >
                <td className="px-3 py-2">{user.id}</td>
                <td className="px-3 py-2">{user.username}</td>
                <td className="px-3 py-2">{user.display_name}</td>
                <td className="px-3 py-2">
                  {formatList(
                    user.roles.map((r) => label('role', r)),
                    locale,
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function BulkImportTab({
  contest,
  participants,
  onUnsavedCredentials,
}: {
  contest: ContestSummary;
  participants: ParticipantItem[];
  /** Told whether created accounts' passwords are shown but not downloaded. */
  onUnsavedCredentials: (unsaved: boolean) => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const sendIdempotent = useIdempotentRequest();
  const [jsonText, setJsonText] = useState('');
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState('');
  // `already-done`: an earlier attempt went through, but its response (with
  // the created users' passwords) was lost and cannot be replayed.
  const [result, setResult] = useState<
    | {
        added: ParticipantIdentity[];
        created: (ParticipantIdentity & { password: string })[];
        already_enrolled: ParticipantIdentity[];
        not_found: string[];
      }
    | 'already-done'
    | null
  >(null);
  // Passwords are shown only here: until they are downloaded, closing the
  // dialog asks first.
  const [downloadedFor, setDownloadedFor] = useState<typeof result>(null);
  const downloaded = downloadedFor !== null && downloadedFor === result;
  const unsaved =
    typeof result === 'object' &&
    result !== null &&
    result.created.length > 0 &&
    !downloaded;
  useEffect(() => {
    onUnsavedCredentials(unsaved);
  }, [unsaved, onUnsavedCredentials]);
  const [preview, setPreview] = useState<{
    willCreate: ParsedBulkUser[];
    willAdd: UserPreviewItem[];
    alreadyEnrolled: UserPreviewItem[];
    existingWithPassword: UserPreviewItem[];
  } | null>(null);

  async function handleReadJsonFile(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    if (!file) return;
    e.target.value = '';
    const text = await readUtf8File(file);
    setPreview(null);
    setResult(null);
    if (text === null) {
      setErrorMsg(t('users.create.notUtf8'));
      return;
    }
    setJsonText(text);
    setErrorMsg('');
  }

  async function handlePreview() {
    setLoadingPreview(true);
    setErrorMsg('');
    setResult(null);
    try {
      const parsed = normalizeBulkUsers(JSON.parse(jsonText));
      const users = await fetchUsersNamed(
        apiClient,
        parsed.map((item) => item.username),
      ).catch(() => {
        throw new BulkUsersError('admin.bulkParticipantsError');
      });

      const allUsersMap = new Map<string, UserPreviewItem>();
      for (const user of users) {
        allUsersMap.set(user.username.toLowerCase(), user);
      }

      const enrolledMap = new Map<string, boolean>();
      for (const participant of participants) {
        enrolledMap.set(participant.username.toLowerCase(), true);
      }

      const willCreate: ParsedBulkUser[] = [];
      const willAdd: UserPreviewItem[] = [];
      const alreadyEnrolled: UserPreviewItem[] = [];
      const existingWithPassword: UserPreviewItem[] = [];

      for (const item of parsed) {
        const key = item.username.toLowerCase();
        const isEnrolled = enrolledMap.has(key);
        const existing = allUsersMap.get(key);

        if (isEnrolled && existing) {
          if (item.password) {
            existingWithPassword.push(existing);
            continue;
          }
          alreadyEnrolled.push(existing);
          continue;
        }

        if (existing) {
          if (item.password) {
            existingWithPassword.push(existing);
            continue;
          }
          willAdd.push(existing);
        } else {
          willCreate.push(item);
        }
      }

      setPreview({
        willCreate,
        willAdd,
        alreadyEnrolled,
        existingWithPassword,
      });
      if (existingWithPassword.length > 0) {
        setErrorMsg(t('admin.bulkParticipantsExistingWithPassword'));
      }
    } catch (error) {
      setErrorMsg(t(bulkUsersProblem(error)));
      setPreview(null);
    } finally {
      setLoadingPreview(false);
    }
  }

  async function handleConfirm() {
    if (!preview || preview.willCreate.length + preview.willAdd.length === 0)
      return;
    if (preview.existingWithPassword.length > 0) {
      setErrorMsg(t('admin.bulkParticipantsExistingWithPassword'));
      return;
    }

    setSubmitting(true);
    setErrorMsg('');
    const body = {
      usernames: preview.willAdd.map((user) => user.username),
      create_users: preview.willCreate.map((entry) => ({
        username: entry.username,
        display_name: entry.display_name,
        password: entry.password,
      })),
    };
    const { data, error } = await sendIdempotent(
      { contestId: contest.id, body },
      (key) =>
        apiClient.POST('/contests/{id}/participants/bulk', {
          headers: { 'Idempotency-Key': key },
          params: { path: { id: contest.id } },
          body,
        }),
    );
    setSubmitting(false);

    const refetchAffected = () => {
      queryClient.invalidateQueries({
        queryKey: ['contest-participants', contest.id],
      });
      queryClient.invalidateQueries({ queryKey: ['admin-users'] });
    };

    const unsettled = unsettledMessage(error, t, {
      refetch: () => {
        refetchAffected();
        // The preview may be stale now: previewing again sorts the users
        // into created, added and enrolled against the refetched lists.
        setPreview(null);
      },
      outcomeUnknownKey: 'admin.bulkParticipantsOutcomeUnknown',
    });
    if (unsettled) {
      setErrorMsg(unsettled);
      toast.warning(unsettled);
      return;
    }

    if (isAlreadyDone(error)) {
      // Nothing left to confirm: sending it again would be a new import.
      setPreview(null);
      setResult('already-done');
      toast.success(t('toast.participant.bulkAlreadyDone'));
    } else if (error || !data) {
      const msg = errorMessage(error, t('admin.bulkParticipantsError'));
      setErrorMsg(msg);
      toast.error(msg);
      return;
    } else {
      setResult(data);
      toast.success(t('toast.participant.bulkSuccess'));
    }
    refetchAffected();
  }

  return (
    <div className="space-y-3">
      <div className="space-y-3">
        <Label htmlFor="bulk-participants-json">
          {t('admin.bulkParticipantsJsonLabel')}
        </Label>
        <Input
          id="bulk-participants-json"
          type="file"
          accept="application/json"
          onChange={handleReadJsonFile}
        />
        <Textarea
          aria-label={t('admin.bulkParticipantsJsonLabel')}
          value={jsonText}
          onChange={(e) => {
            setJsonText(e.target.value);
            setPreview(null);
            setResult(null);
            setErrorMsg('');
          }}
          rows={6}
          placeholder={t('admin.bulkParticipantsJsonPlaceholder')}
        />
        <Button
          variant="outline"
          onClick={handlePreview}
          disabled={loadingPreview || !jsonText.trim()}
        >
          <Upload className="h-4 w-4 mr-1" />
          {loadingPreview
            ? t('admin.loading')
            : t('admin.bulkParticipantsPreview')}
        </Button>
      </div>

      {errorMsg && (
        <div className="rounded-md border border-destructive/20 bg-destructive/10 px-4 py-3 text-sm text-destructive">
          {errorMsg}
        </div>
      )}

      {preview && (
        <div className="space-y-3 rounded-md border p-4">
          <Label className="text-sm font-medium">
            {t('admin.bulkParticipantsPreviewTitle')}
          </Label>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <div className="rounded-md border p-3">
              <p className="text-xs text-muted-foreground mb-1">
                {t('admin.bulkParticipantsWillCreate')}
              </p>
              <p className="text-lg font-semibold">
                {preview.willCreate.length}
              </p>
            </div>
            <div className="rounded-md border p-3">
              <p className="text-xs text-muted-foreground mb-1">
                {t('admin.bulkParticipantsWillAdd')}
              </p>
              <p className="text-lg font-semibold">{preview.willAdd.length}</p>
            </div>
            <div className="rounded-md border p-3">
              <p className="text-xs text-muted-foreground mb-1">
                {t('admin.bulkParticipantsAlreadyEnrolled')}
              </p>
              <p className="text-lg font-semibold">
                {preview.alreadyEnrolled.length}
              </p>
            </div>
            <div className="rounded-md border p-3">
              <p className="text-xs text-muted-foreground mb-1">
                {t('admin.bulkParticipantsExistingWithPasswordList')}
              </p>
              <p
                className={`text-lg font-semibold ${preview.existingWithPassword.length > 0 ? 'text-destructive' : ''}`}
              >
                {preview.existingWithPassword.length}
              </p>
            </div>
          </div>

          {preview.willCreate.length > 0 && (
            <div className="rounded-md border overflow-hidden">
              <div className="px-3 py-2 border-b bg-muted/40 text-sm font-medium">
                {t('admin.bulkParticipantsWillCreateList')}
              </div>
              <div className="max-h-60 overflow-y-auto">
                <table className="w-full text-sm">
                  <thead>
                    <tr className={TABLE_HEAD_ROW}>
                      <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
                      <th className={TABLE_HEAD_CELL}>
                        {t('auth.displayName')}
                      </th>
                      <th className={TABLE_HEAD_CELL}>
                        {t('admin.field.password')}
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {preview.willCreate.map((entry) => (
                      <tr
                        key={`create-${entry.username}`}
                        className="border-b last:border-0"
                      >
                        <td className="px-3 py-2">{entry.username}</td>
                        <td className="px-3 py-2">{entry.display_name}</td>
                        <td className="px-3 py-2 text-xs text-muted-foreground">
                          {entry.password ??
                            t('admin.bulkParticipantsAutoPassword')}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}

          <PreviewUserTable
            title={t('admin.bulkParticipantsWillAddList')}
            users={preview.willAdd}
          />
          <PreviewUserTable
            title={t('admin.bulkParticipantsAlreadyEnrolledList')}
            users={preview.alreadyEnrolled}
          />
          <PreviewUserTable
            title={t('admin.bulkParticipantsExistingWithPasswordList')}
            users={preview.existingWithPassword}
          />

          <DialogFooter>
            <Button
              onClick={handleConfirm}
              disabled={
                submitting ||
                preview.willCreate.length + preview.willAdd.length === 0 ||
                preview.existingWithPassword.length > 0
              }
            >
              {submitting
                ? t('admin.saving')
                : t('admin.bulkParticipantsConfirm')}
            </Button>
          </DialogFooter>
        </div>
      )}

      {result === 'already-done' && (
        <div role="status" className="space-y-1 rounded-md border p-4">
          <p className="text-sm font-medium">
            {t('toast.participant.bulkAlreadyDone')}
          </p>
          <p className="text-sm text-muted-foreground">
            {t('admin.bulkParticipantsAlreadyDoneDesc')}
          </p>
        </div>
      )}

      {result && result !== 'already-done' && (
        <div className="space-y-3 rounded-md border p-4">
          <Label className="text-sm font-medium">
            {t('admin.bulkParticipantsResultTitle')}
          </Label>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <div className="rounded-md border p-3">
              <p className="text-xs text-muted-foreground mb-1">
                {t('admin.bulkParticipantsCreated')}
              </p>
              <p className="text-lg font-semibold">{result.created.length}</p>
            </div>
            <div className="rounded-md border p-3">
              <p className="text-xs text-muted-foreground mb-1">
                {t('admin.bulkParticipantsAdded')}
              </p>
              <p className="text-lg font-semibold">{result.added.length}</p>
            </div>
            <div className="rounded-md border p-3">
              <p className="text-xs text-muted-foreground mb-1">
                {t('admin.bulkParticipantsSkipped')}
              </p>
              <p className="text-lg font-semibold">
                {result.already_enrolled.length}
              </p>
            </div>
            <div className="rounded-md border p-3">
              <p className="text-xs text-muted-foreground mb-1">
                {t('admin.bulkParticipantsNotFound')}
              </p>
              <p className="text-lg font-semibold">{result.not_found.length}</p>
            </div>
          </div>

          {result.created.length > 0 && (
            <div className="rounded-md border overflow-hidden">
              <div className="p-2">
                <Button
                  variant="outline"
                  onClick={() => {
                    downloadUserCredentials(
                      result.created,
                      `contest-${contest.id}-user-credentials.csv`,
                    );
                    setDownloadedFor(result);
                  }}
                >
                  <Download className="mr-2 h-4 w-4" />
                  {t('users.create.download')}
                </Button>
              </div>
              <div className="max-h-60 overflow-y-auto">
                <table className="w-full text-sm">
                  <thead>
                    <tr className={TABLE_HEAD_ROW}>
                      <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
                      <th className={TABLE_HEAD_CELL}>
                        {t('auth.displayName')}
                      </th>
                      <th className={TABLE_HEAD_CELL}>
                        {t('admin.field.password')}
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {result.created.map((entry) => (
                      <tr
                        key={entry.user_id}
                        className="border-b last:border-0"
                      >
                        <td className="px-3 py-2">{entry.username}</td>
                        <td className="px-3 py-2">{entry.display_name}</td>
                        <td className="px-3 py-2 font-mono text-xs">
                          {entry.password}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}

          {result.added.length > 0 && (
            <div className="rounded-md border overflow-hidden">
              <div className="px-3 py-2 border-b bg-muted/40 text-sm font-medium">
                {t('admin.bulkParticipantsAddedList')}
              </div>
              <div className="max-h-60 overflow-y-auto">
                <table className="w-full text-sm">
                  <thead>
                    <tr className={TABLE_HEAD_ROW}>
                      <th className={TABLE_HEAD_CELL}>#</th>
                      <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
                      <th className={TABLE_HEAD_CELL}>
                        {t('auth.displayName')}
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {result.added.map((entry) => (
                      <tr
                        key={entry.user_id}
                        className="border-b last:border-0"
                      >
                        <td className="px-3 py-2">{entry.user_id}</td>
                        <td className="px-3 py-2">{entry.username}</td>
                        <td className="px-3 py-2">{entry.display_name}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

// -- CSV Roster Tab --

/** Rows a roster table shows per page: a 10,000-row file stays fast. */
const ROSTER_PAGE_SIZE = 50;

/** Roster rows with a note each: a skipped row's reason, or none. */
function RosterRowsTable({
  title,
  rows,
  noteHeader,
}: {
  title: string;
  rows: (RosterEntry & { note?: string })[];
  /** The note column's header: by default, the reason a row was skipped. */
  noteHeader?: string;
}) {
  const { t } = useTranslation();
  if (rows.length === 0) return null;
  return (
    <div className="rounded-md border overflow-hidden">
      <div className="px-3 py-2 border-b bg-muted/40 text-sm font-medium">
        {title}
      </div>
      <div className="px-2 pb-1">
        <PaginatedList items={rows} pageSize={ROSTER_PAGE_SIZE}>
          {(page) => (
            <div className="max-h-60 overflow-y-auto">
              <table className="w-full text-sm">
                <thead>
                  <tr className={TABLE_HEAD_ROW}>
                    <th className={TABLE_HEAD_CELL}>
                      {t('admin.csvEnroll.row')}
                    </th>
                    <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
                    <th className={TABLE_HEAD_CELL}>
                      {noteHeader ?? t('admin.csvEnroll.note')}
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {page.map((entry) => (
                    <tr key={entry.row} className="border-b last:border-0">
                      <td className="px-3 py-2 tabular-nums">{entry.row}</td>
                      <td className="px-3 py-2">{entry.username}</td>
                      <td className="px-3 py-2 text-muted-foreground">
                        {entry.note}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </PaginatedList>
      </div>
    </div>
  );
}

function CountCard({ label, value }: { label: string; value: number }) {
  return (
    <div className="rounded-md border p-3">
      <p className="text-xs text-muted-foreground mb-1">{label}</p>
      <p className="text-lg font-semibold tabular-nums">{value}</p>
    </div>
  );
}

/** A rename as a roster table row: the name it had, and the one it takes. */
function renameRow(rename: RosterRename): RosterEntry & { note: string } {
  return {
    row: rename.row,
    username: rename.username,
    note: `${rename.from} → ${rename.to}`,
  };
}

/** What confirming a CSV roster does, as its preview shows it. */
type CsvEnrollPreview = {
  roster: EnrollmentRoster;
  toEnroll: RosterEntry[];
  alreadyEnrolled: number;
  /** The accounts whose display names the roster changes. */
  renames: RosterRename[];
};

/** How many display names a roster import sets at once. */
const RENAME_CONCURRENCY = 8;

/**
 * Sets each account's display name as `renames` says, a few at a time, and
 * returns the renames that failed.
 */
async function applyRenames(
  apiClient: ApiClient,
  renames: readonly RosterRename[],
): Promise<RosterRename[]> {
  const failed: RosterRename[] = [];
  let next = 0;
  const worker = async () => {
    while (next < renames.length) {
      const rename = renames[next++];
      const { error } = await apiClient
        .PATCH('/users/{id}', {
          params: { path: { id: rename.user_id } },
          body: { display_name: rename.to },
        })
        .catch((error: unknown) => ({ error }));
      if (error) failed.push(rename);
    }
  };
  await Promise.all(
    Array.from(
      { length: Math.min(RENAME_CONCURRENCY, renames.length) },
      worker,
    ),
  );
  return failed.sort((a, b) => a.row - b.row);
}

/**
 * Enrols the accounts a CSV roster names, the same roster the user import
 * reads, and gives each the display name its `display_name` column names:
 * accounts made before the roster, with no names or placeholder ones, take
 * the roster's (a team's name, which the scoreboards show). A row that
 * cannot be enrolled (an invalid or repeated username, or one no account
 * has) is named by its row, and the rest are enrolled in one request.
 */
function CsvEnrollTab({
  contest,
  participants,
}: {
  contest: ContestSummary;
  participants: ParticipantItem[];
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const sendIdempotent = useIdempotentRequest();
  const [csvText, setCsvText] = useState('');
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState('');
  const [preview, setPreview] = useState<CsvEnrollPreview | null>(null);
  const [result, setResult] = useState<
    | {
        added: number;
        alreadyEnrolled: number;
        notFound: RosterEntry[];
        renamed: number;
        renameFailed: RosterRename[];
      }
    | 'already-done'
    | null
  >(null);

  const reset = () => {
    setPreview(null);
    setResult(null);
    setErrorMsg('');
  };

  async function handleReadFile(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    if (!file) return;
    e.target.value = '';
    const text = await readUtf8File(file);
    reset();
    if (text === null) {
      setErrorMsg(t('users.create.notUtf8'));
      return;
    }
    setCsvText(text);
  }

  async function handlePreview() {
    reset();
    setLoadingPreview(true);
    try {
      const roster = parseEnrollmentRoster(csvText);
      const enrolled = new Set(
        participants.map((p) => p.username.toLowerCase()),
      );
      const toEnroll = roster.entries.filter(
        (entry) => !enrolled.has(entry.username.toLowerCase()),
      );
      // The accounts the roster names, read only when it gives names: their
      // display names now, to show which ones the roster changes.
      const named = roster.entries.filter(
        (entry) => entry.display_name !== undefined,
      );
      const accounts =
        named.length === 0
          ? []
          : await fetchUsersNamed(
              apiClient,
              named.map((entry) => entry.username),
            ).catch(() => {
              throw new BulkUsersError('admin.bulkParticipantsError');
            });
      setPreview({
        roster,
        toEnroll,
        alreadyEnrolled: roster.entries.length - toEnroll.length,
        renames: rosterRenames(named, accounts),
      });
    } catch (error) {
      setErrorMsg(t(bulkUsersProblem(error)));
    } finally {
      setLoadingPreview(false);
    }
  }

  const refetchAffected = () => {
    queryClient.invalidateQueries({
      queryKey: ['contest-participants', contest.id],
    });
    queryClient.invalidateQueries({ queryKey: ['admin-users'] });
  };

  async function handleConfirm() {
    if (!preview) return;
    if (preview.toEnroll.length === 0 && preview.renames.length === 0) return;
    setSubmitting(true);
    setErrorMsg('');
    try {
      await confirm(preview);
    } finally {
      setSubmitting(false);
    }
    refetchAffected();
  }

  async function confirm(preview: CsvEnrollPreview) {
    let added = 0;
    let alreadyEnrolled = preview.alreadyEnrolled;
    let notFound: RosterEntry[] = [];
    if (preview.toEnroll.length > 0) {
      const body = {
        usernames: preview.toEnroll.map((entry) => entry.username),
      };
      const { data, error } = await sendIdempotent(
        { contestId: contest.id, body },
        (key) =>
          apiClient.POST('/contests/{id}/participants/bulk', {
            headers: { 'Idempotency-Key': key },
            params: { path: { id: contest.id } },
            body,
          }),
      );
      const unsettled = unsettledMessage(error, t, {
        refetch: () => {
          refetchAffected();
          setPreview(null);
        },
        outcomeUnknownKey: 'admin.bulkParticipantsOutcomeUnknown',
      });
      if (unsettled) {
        setErrorMsg(unsettled);
        toast.warning(unsettled);
        return;
      }
      if (isAlreadyDone(error)) {
        setPreview(null);
        setResult('already-done');
        toast.success(t('toast.participant.bulkAlreadyDone'));
        return;
      }
      if (error || !data) {
        const msg = errorMessage(error, t('admin.bulkParticipantsError'));
        setErrorMsg(msg);
        toast.error(msg);
        return;
      }
      added = data.added.length;
      alreadyEnrolled += data.already_enrolled.length;
      notFound = notFoundRows(preview.roster, data.not_found);
    }

    // Names go to every account the roster names, enrolled before or now.
    const renameFailed = await applyRenames(apiClient, preview.renames);
    setResult({
      added,
      alreadyEnrolled,
      notFound,
      renamed: preview.renames.length - renameFailed.length,
      renameFailed,
    });
    if (renameFailed.length > 0) {
      toast.error(t('admin.csvEnroll.renameFailed'));
    } else {
      toast.success(t('toast.participant.bulkSuccess'));
    }

    // The roster's seats go to every contestant it names who is enrolled
    // now, the ones enrolled before included.
    const missing = new Set(notFound.map((e) => e.username.toLowerCase()));
    const toSeat = preview.roster.entries.filter(
      (e) => !missing.has(e.username.toLowerCase()),
    );
    if (preview.roster.hasSeats && toSeat.length > 0) {
      const seats = await assignSeats(
        apiClient,
        contest.id,
        toSeat,
        participants,
      );
      if (seats.error || !seats.data) {
        toast.error(errorMessage(seats.error, t('admin.seats.error')));
      } else {
        toast.success(t('admin.seats.success', { count: seats.data.updated }));
      }
    }
  }

  const reasonNote = {
    invalid: t('admin.csvEnroll.invalid'),
    invalidName: t('admin.csvEnroll.invalidName'),
    invalidMembers: t('admin.csvEnroll.invalidMembers'),
    invalidProfile: t('admin.csvEnroll.invalidProfile'),
    duplicate: t('admin.csvEnroll.duplicate'),
  };

  return (
    <div className="space-y-3">
      <div className="space-y-3">
        <Label htmlFor="csv-enroll-file">{t('admin.csvEnroll.label')}</Label>
        <p className="text-xs text-muted-foreground">
          {t('admin.csvEnroll.description')}
        </p>
        <Input
          id="csv-enroll-file"
          type="file"
          accept=".csv,text/csv"
          onChange={handleReadFile}
        />
        <Textarea
          aria-label={t('admin.csvEnroll.label')}
          value={csvText}
          onChange={(e) => {
            setCsvText(e.target.value);
            reset();
          }}
          rows={6}
          placeholder={t('admin.csvEnroll.placeholder')}
        />
        <Button
          variant="outline"
          onClick={handlePreview}
          disabled={loadingPreview || !csvText.trim()}
        >
          <Upload className="h-4 w-4 mr-1" />
          {loadingPreview
            ? t('admin.loading')
            : t('admin.bulkParticipantsPreview')}
        </Button>
      </div>

      {errorMsg && (
        <div className="rounded-md border border-destructive/20 bg-destructive/10 px-4 py-3 text-sm text-destructive">
          {errorMsg}
        </div>
      )}

      {preview && (
        <div className="space-y-3 rounded-md border p-4">
          <Label className="text-sm font-medium">
            {t('admin.bulkParticipantsPreviewTitle')}
          </Label>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <CountCard
              label={t('admin.bulkParticipantsWillAdd')}
              value={preview.toEnroll.length}
            />
            <CountCard
              label={t('admin.bulkParticipantsAlreadyEnrolled')}
              value={preview.alreadyEnrolled}
            />
            <CountCard
              label={t('admin.csvEnroll.willRename')}
              value={preview.renames.length}
            />
            <CountCard
              label={t('admin.csvEnroll.skipped')}
              value={preview.roster.skipped.length}
            />
          </div>
          <RosterRowsTable
            title={t('admin.csvEnroll.willRenameList')}
            rows={preview.renames.map(renameRow)}
            noteHeader={t('auth.displayName')}
          />
          <RosterRowsTable
            title={t('admin.csvEnroll.skippedList')}
            rows={preview.roster.skipped.map((entry) => ({
              ...entry,
              note: reasonNote[entry.reason],
            }))}
          />
          <DialogFooter>
            <Button
              onClick={handleConfirm}
              disabled={
                submitting ||
                preview.toEnroll.length + preview.renames.length === 0
              }
            >
              {submitting
                ? t('admin.saving')
                : t('admin.bulkParticipantsConfirm')}
            </Button>
          </DialogFooter>
        </div>
      )}

      {result === 'already-done' && (
        <div role="status" className="rounded-md border p-4 text-sm">
          {t('toast.participant.bulkAlreadyDone')}
        </div>
      )}

      {result && result !== 'already-done' && (
        <div className="space-y-3 rounded-md border p-4">
          <Label className="text-sm font-medium">
            {t('admin.bulkParticipantsResultTitle')}
          </Label>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <CountCard
              label={t('admin.bulkParticipantsAdded')}
              value={result.added}
            />
            <CountCard
              label={t('admin.bulkParticipantsSkipped')}
              value={result.alreadyEnrolled}
            />
            <CountCard
              label={t('admin.csvEnroll.renamed')}
              value={result.renamed}
            />
            <CountCard
              label={t('admin.bulkParticipantsNotFound')}
              value={result.notFound.length}
            />
          </div>
          <RosterRowsTable
            title={t('admin.csvEnroll.renameFailedList')}
            rows={result.renameFailed.map(renameRow)}
            noteHeader={t('auth.displayName')}
          />
          <RosterRowsTable
            title={t('admin.csvEnroll.notFoundList')}
            rows={result.notFound.map((entry) => ({
              ...entry,
              note: t('admin.csvEnroll.noAccount'),
            }))}
          />
        </div>
      )}
    </div>
  );
}

/** Seats the roster rows that say where a contestant sits, in one request. */
async function assignSeats(
  apiClient: ApiClient,
  contestId: number,
  entries: RosterEntry[],
  participants: readonly ParticipantItem[],
) {
  return apiClient.PUT('/contests/{id}/participants/seats', {
    params: { path: { id: contestId } },
    body: { seats: seatsToAssign(entries, participants) },
  });
}

/**
 * Seats a contest's participants from a seat plan: a CSV of username, room
 * and seat, the sheet a venue hands over. Rows for accounts not enrolled are
 * named, and the rest are seated in one request.
 */
function SeatsTab({
  contest,
  participants,
}: {
  contest: ContestSummary;
  participants: ParticipantItem[];
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const [csvText, setCsvText] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState('');
  const [preview, setPreview] = useState<{
    plan: EnrollmentRoster;
    toSeat: RosterEntry[];
    notEnrolled: RosterEntry[];
  } | null>(null);
  const [result, setResult] = useState<{
    updated: number;
    notEnrolled: RosterEntry[];
  } | null>(null);

  const seated = participants.filter((p) => p.seat).length;

  const reset = () => {
    setPreview(null);
    setResult(null);
    setErrorMsg('');
  };

  async function handleReadFile(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    if (!file) return;
    e.target.value = '';
    const text = await readUtf8File(file);
    reset();
    if (text === null) {
      setErrorMsg(t('users.create.notUtf8'));
      return;
    }
    setCsvText(text);
  }

  function handlePreview() {
    reset();
    try {
      const plan = parseSeatPlan(csvText);
      const enrolled = new Set(
        participants.map((p) => p.username.toLowerCase()),
      );
      setPreview({
        plan,
        toSeat: plan.entries.filter((e) =>
          enrolled.has(e.username.toLowerCase()),
        ),
        notEnrolled: plan.entries.filter(
          (e) => !enrolled.has(e.username.toLowerCase()),
        ),
      });
    } catch (error) {
      setErrorMsg(t(bulkUsersProblem(error)));
    }
  }

  async function handleConfirm() {
    if (!preview || preview.toSeat.length === 0) return;
    setSubmitting(true);
    setErrorMsg('');
    const { data, error } = await assignSeats(
      apiClient,
      contest.id,
      preview.toSeat,
      participants,
    );
    setSubmitting(false);
    if (error || !data) {
      const msg = errorMessage(error, t('admin.seats.error'));
      setErrorMsg(msg);
      toast.error(msg);
      return;
    }
    const missing = new Set(data.not_enrolled.map((u) => u.toLowerCase()));
    setResult({
      updated: data.updated,
      notEnrolled: [
        ...preview.notEnrolled,
        ...preview.toSeat.filter((e) => missing.has(e.username.toLowerCase())),
      ],
    });
    setPreview(null);
    toast.success(t('admin.seats.success', { count: data.updated }));
    void queryClient.invalidateQueries({
      queryKey: ['contest-participants', contest.id],
    });
  }

  function downloadTemplate() {
    downloadCsv(
      {
        columns: ['username', 'room', 'seat', 'members', ...PROFILE_FIELDS],
        rows: participants
          .filter((p) => !p.is_deleted)
          .map((p) => [
            p.username,
            p.room ?? '',
            p.seat ?? '',
            joinMembers(p.members ?? []),
            ...PROFILE_FIELDS.map((field) => p[field] ?? ''),
          ]),
      },
      `seats-contest-${contest.id}.csv`,
    );
  }

  const reasonNote = {
    invalid: t('admin.csvEnroll.invalid'),
    invalidName: t('admin.csvEnroll.invalidName'),
    invalidMembers: t('admin.csvEnroll.invalidMembers'),
    invalidProfile: t('admin.csvEnroll.invalidProfile'),
    duplicate: t('admin.csvEnroll.duplicate'),
  };

  return (
    <div className="space-y-3">
      <div className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <Label htmlFor="seat-plan-file">{t('admin.seats.label')}</Label>
          <Badge variant="secondary" className="text-xs">
            {t('admin.seats.coverage', {
              seated: String(seated),
              total: String(participants.length),
            })}
          </Badge>
        </div>
        <p className="text-xs text-muted-foreground">
          {t('admin.seats.description')}
        </p>
        <div className="flex flex-wrap gap-2">
          <Input
            id="seat-plan-file"
            type="file"
            accept=".csv,text/csv"
            onChange={handleReadFile}
            className="flex-1"
          />
          <Button
            variant="outline"
            onClick={downloadTemplate}
            disabled={participants.length === 0}
          >
            <Download className="h-4 w-4 mr-1" />
            {t('admin.seats.template')}
          </Button>
        </div>
        <Textarea
          aria-label={t('admin.seats.label')}
          value={csvText}
          onChange={(e) => {
            setCsvText(e.target.value);
            reset();
          }}
          rows={6}
          placeholder={t('admin.seats.placeholder')}
        />
        <Button
          variant="outline"
          onClick={handlePreview}
          disabled={!csvText.trim()}
        >
          <Upload className="h-4 w-4 mr-1" />
          {t('admin.bulkParticipantsPreview')}
        </Button>
      </div>

      {errorMsg && (
        <div className="rounded-md border border-destructive/20 bg-destructive/10 px-4 py-3 text-sm text-destructive">
          {errorMsg}
        </div>
      )}

      {preview && (
        <div className="space-y-3 rounded-md border p-4">
          <Label className="text-sm font-medium">
            {t('admin.bulkParticipantsPreviewTitle')}
          </Label>
          <div className="grid grid-cols-3 gap-3">
            <CountCard
              label={t('admin.seats.willSeat')}
              value={preview.toSeat.length}
            />
            <CountCard
              label={t('admin.seats.notEnrolled')}
              value={preview.notEnrolled.length}
            />
            <CountCard
              label={t('admin.csvEnroll.skipped')}
              value={preview.plan.skipped.length}
            />
          </div>
          <RosterRowsTable
            title={t('admin.seats.notEnrolledList')}
            rows={preview.notEnrolled.map((entry) => ({
              ...entry,
              note: seatLabel(entry.room, entry.seat) ?? '',
            }))}
          />
          <RosterRowsTable
            title={t('admin.csvEnroll.skippedList')}
            rows={preview.plan.skipped.map((entry) => ({
              ...entry,
              note: reasonNote[entry.reason],
            }))}
          />
          <DialogFooter>
            <Button
              onClick={handleConfirm}
              disabled={submitting || preview.toSeat.length === 0}
            >
              {submitting
                ? t('admin.saving')
                : t('admin.seats.confirm', { count: preview.toSeat.length })}
            </Button>
          </DialogFooter>
        </div>
      )}

      {result && (
        <div role="status" className="space-y-3 rounded-md border p-4">
          <p className="text-sm font-medium">
            {t('admin.seats.success', { count: result.updated })}
          </p>
          <RosterRowsTable
            title={t('admin.seats.notEnrolledList')}
            rows={result.notEnrolled.map((entry) => ({
              ...entry,
              note: seatLabel(entry.room, entry.seat) ?? '',
            }))}
          />
        </div>
      )}
    </div>
  );
}

// -- Main Dialog --

/**
 * What the dialog opens on: the participant list, or one of the ways to
 * change it. The list is the only view; adding, importing and seating are
 * actions taken from it, each opened in place with a way back.
 */
export type ParticipantsTab =
  | 'enrolled'
  | 'add'
  | 'bulk'
  | 'csv'
  | 'seats'
  | 'pictures';
type ParticipantsAction = Exclude<ParticipantsTab, 'enrolled'>;
type ParticipantsView = 'participants' | 'time' | 'batches';

const actionOf = (tab: ParticipantsTab): ParticipantsAction | null =>
  tab === 'enrolled' ? null : tab;

const ADD_ACTIONS = [
  {
    action: 'add',
    icon: Search,
    label: 'admin.participants.action.add',
    hint: 'admin.participants.action.addHint',
  },
  {
    action: 'bulk',
    icon: Upload,
    label: 'admin.participants.action.bulk',
    hint: 'admin.participants.action.bulkHint',
  },
  {
    action: 'csv',
    icon: FileSpreadsheet,
    label: 'admin.participants.action.csv',
    hint: 'admin.participants.action.csvHint',
  },
] as const;

const ACTION_TITLE = {
  add: 'admin.participants.action.add',
  bulk: 'admin.participants.action.bulk',
  csv: 'admin.participants.action.csv',
  seats: 'admin.participants.action.seats',
  pictures: 'admin.participants.action.pictures',
} as const satisfies Record<ParticipantsAction, string>;

function ParticipantActions({
  onPick,
}: {
  onPick: (action: ParticipantsAction) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Button variant="outline" size="sm" onClick={() => onPick('pictures')}>
        <ImagePlus className="mr-1.5 h-4 w-4" />
        {t('admin.participants.action.pictures')}
      </Button>
      <Button variant="outline" size="sm" onClick={() => onPick('seats')}>
        <Armchair className="mr-1.5 h-4 w-4" />
        {t('admin.participants.action.seats')}
      </Button>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button size="sm">
            <UserPlus className="mr-1.5 h-4 w-4" />
            {t('admin.participants.action.addMenu')}
            <ChevronDown className="ml-1 h-4 w-4" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-72">
          {ADD_ACTIONS.map(({ action, icon: Icon, label, hint }) => (
            <DropdownMenuItem
              key={action}
              className="items-start gap-3 py-2"
              onSelect={() => onPick(action)}
            >
              <Icon className="mt-0.5 h-4 w-4 shrink-0" />
              <span className="flex flex-col gap-0.5">
                <span className="font-medium">{t(label)}</span>
                <span className="text-xs text-muted-foreground">{t(hint)}</span>
              </span>
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

export function ManageParticipantsDialog({
  contest,
  open,
  onOpenChange,
  initialTab = 'enrolled',
}: {
  contest: ContestSummary;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** What the dialog opens on. */
  initialTab?: ParticipantsTab;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const [action, setAction] = useState<ParticipantsAction | null>(() =>
    actionOf(initialTab),
  );
  const [view, setView] = useState<ParticipantsView>('participants');
  const [unsavedCredentials, setUnsavedCredentials] = useState(false);
  const [confirm, confirmDialog] = useConfirmDialog();
  const requestOpenChange = (next: boolean) => {
    if (next || !unsavedCredentials) {
      onOpenChange(next);
      return;
    }
    confirm({
      title: t('users.create.closeUnsavedTitle'),
      description: t('users.create.closeUnsavedDesc'),
      confirmLabel: t('users.create.closeUnsaved'),
      destructive: true,
      onConfirm: () => {
        setUnsavedCredentials(false);
        onOpenChange(false);
      },
    });
  };

  const participantsQuery = useQuery({
    queryKey: ['contest-participants', contest.id],
    queryFn: () => fetchParticipants(apiClient, contest.id),
    enabled: open,
  });

  useEffect(() => {
    if (open) {
      setAction(actionOf(initialTab));
      setView('participants');
    }
  }, [open, initialTab]);

  return (
    <Dialog open={open} onOpenChange={requestOpenChange}>
      {/* One height for every view and page, so switching tabs or paging
          never resizes the dialog: what overflows scrolls inside it. */}
      <DialogContent className="flex h-[min(56rem,calc(100dvh-2rem))] max-w-6xl flex-col overflow-hidden">
        <DialogHeader>
          <div className="flex items-center gap-2">
            {action && (
              <Button
                variant="ghost"
                size="icon"
                className="-ml-2 h-8 w-8"
                aria-label={t('admin.participants.backToList')}
                onClick={() => setAction(null)}
              >
                <ArrowLeft className="h-4 w-4" />
              </Button>
            )}
            <DialogTitle>
              {action ? t(ACTION_TITLE[action]) : t('admin.participants.title')}
            </DialogTitle>
          </div>
          <DialogDescription>{contest.title}</DialogDescription>
        </DialogHeader>

        <QueryView
          query={participantsQuery}
          failure={t('admin.participants.loadFailed')}
        >
          {(participants) => (
            <div className="-mr-2 min-h-0 flex-1 overflow-y-auto px-0.5 pr-2 [scrollbar-gutter:stable]">
              {/* Two views of the contestants, left behind while an action
                  is open: the list, and the log of changes to their time. */}
              {action === null && (
                <Tabs
                  value={view}
                  onValueChange={(next) => setView(next as ParticipantsView)}
                >
                  <TabsList className="shrink-0">
                    <TabsTrigger
                      value="participants"
                      className="text-xs sm:text-sm"
                    >
                      <Users className="mr-1.5 h-3.5 w-3.5" />
                      {t('admin.participants.view.list')}
                    </TabsTrigger>
                    <TabsTrigger value="time" className="text-xs sm:text-sm">
                      <Clock className="mr-1.5 h-3.5 w-3.5" />
                      {t('admin.participants.view.timeLog')}
                    </TabsTrigger>
                    <TabsTrigger value="batches" className="text-xs sm:text-sm">
                      <History className="mr-1.5 h-3.5 w-3.5" />
                      {t('admin.participants.view.batches')}
                    </TabsTrigger>
                  </TabsList>
                  <TabsContent value="participants">
                    <EnrolledTab
                      contest={contest}
                      participants={participants}
                      toolbar={<ParticipantActions onPick={setAction} />}
                    />
                  </TabsContent>
                  <TabsContent value="time">
                    <TimeLogTab contestId={contest.id} />
                  </TabsContent>
                  <TabsContent value="batches">
                    <BatchHistoryTab contestId={contest.id} />
                  </TabsContent>
                </Tabs>
              )}
              {action === 'add' && <AddParticipantsTab contest={contest} />}
              {/* The imports stay mounted while the list or another action
                  shows, so an import's result (with created passwords) and
                  its pasted input survive going back to the list. */}
              <div hidden={action !== 'bulk'}>
                <BulkImportTab
                  contest={contest}
                  participants={participants}
                  onUnsavedCredentials={setUnsavedCredentials}
                />
              </div>
              <div hidden={action !== 'csv'}>
                <CsvEnrollTab contest={contest} participants={participants} />
              </div>
              {action === 'seats' && (
                <SeatsTab contest={contest} participants={participants} />
              )}
              {action === 'pictures' && (
                <PicturesTab contestId={contest.id} teams={participants} />
              )}
            </div>
          )}
        </QueryView>
      </DialogContent>
      {confirmDialog}
    </Dialog>
  );
}
