import {
  API_LIMITS,
  type ApiClient,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import {
  type ContestSummary,
  DisqualifiedBadge,
  DisqualifyDialog,
  type ParticipantDisqualification,
} from '@broccoli/web-sdk/contest';
import {
  isAlreadyDone,
  useDebouncedValue,
  useIdempotentRequest,
  useQueryState,
} from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  Button,
  DataTable,
  type DataTableColumn,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  FilterDropdown,
  Input,
  Label,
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
  Clock,
  Eraser,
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
import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { toast } from 'sonner';

import { ImportTeams } from '@/features/admin/components/ImportTeams';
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
import { SeatWarning } from '@/features/admin/components/SeatChart';
import { SeatingTab } from '@/features/admin/components/SeatingTab';
import {
  PicturesTab,
  TeamPicturesCell,
} from '@/features/admin/components/TeamPictures';
import type { BatchTargets } from '@/features/admin/participant-batch';
import {
  naturalCompare,
  newSeatingIssues,
  readSeating,
} from '@/features/admin/seat-plan';
import {
  type ImportHold,
  PasswordsLeaveGuard,
} from '@/features/user-management/components/PasswordsLeaveGuard';
import {
  joinMembers,
  PROFILE_FIELDS,
  PROFILE_MAX_CHARS,
  type ProfileField,
  splitMembers,
} from '@/features/user-management/lib/bulk-users';
import { changedFields } from '@/lib/changed-fields';
import { toastUnsettled } from '@/lib/idempotency-feedback';

// -- Types --

type ParticipantItem = {
  user_id: number;
  username: string;
  display_name: string;
  is_deleted: boolean;
  registered_at: string;
  room?: string | null;
  seat?: string | null;
  /** The hostname of the team's machine. */
  machine?: string | null;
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
  const { data, error } = await apiClient.GET('/users/lookup', {
    params: {
      query: {
        not_in_contest: contestId,
        search: search || undefined,
        per_page: ADDABLE_PAGE,
      },
    },
  });
  if (error) throw error;
  return data;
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

/** The room filter's values that are not a room; a room is `=` and its name. */
const ANY_ROOM = 'any';
const NO_ROOM = 'none';

/** The rooms teams sit in, in natural order, and whether any team has none. */
function roomsOf(participants: ParticipantItem[]) {
  const named = new Set<string>();
  let unroomed = false;
  for (const p of participants) {
    if (p.is_deleted) continue;
    if (p.room) named.add(p.room);
    else unroomed = true;
  }
  return { named: [...named].sort(naturalCompare), unroomed };
}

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
    room?: string;
  } & RosterFilters,
) {
  const { data, error } = await apiClient.GET(
    '/contests/{id}/participants/roster',
    { params: { path: { id: contestId }, query: params } },
  );
  if (error) throw error;
  return data;
}

/**
 * The roster rows of `ids`, with their time: read a page at a time until
 * each is found, since a pasted list names teams on any page.
 */
async function fetchRosterRows(
  apiClient: ApiClient,
  contestId: number,
  ids: ReadonlySet<number>,
) {
  const rows = new Map<number, RosterItem>();
  for (let page = 1; rows.size < ids.size; page += 1) {
    const { data, pagination } = await fetchRoster(apiClient, contestId, {
      page,
      per_page: API_LIMITS.pageMax,
    });
    for (const row of data)
      if (ids.has(row.user_id)) rows.set(row.user_id, row);
    if (page >= pagination.total_pages) break;
  }
  return rows;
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
  const announceChange = useAnnounceChange();
  const errorMessage = useErrorMessage();
  // Under the contest's participants, so whatever changes them (a seat, a
  // seat plan, an enrollment) refreshes the roster.
  const rosterKey = ['contest-participants', contest.id, 'roster'] as const;
  // Rows picked for a change to many contestants' time, kept across pages.
  const [selected, setSelected] = useState<Map<number, RosterItem>>(
    () => new Map(),
  );
  // Every row a page was read with, so a selection of ids from any page is
  // a selection of rows.
  const readRows = useRef(new Map<number, RosterItem>());
  const [adjusting, setAdjusting] = useState<RosterItem[] | null>(null);
  const [judged, setJudged] = useState<RosterItem | null>(null);
  const [filters, setFilters] = useState<RosterFilters>({});
  // One room's teams: a room as stored, '' for teams with no room, or null
  // for every team.
  const [room, setRoom] = useState<string | null>(null);
  const rooms = useMemo(() => roomsOf(participants), [participants]);
  const roomFilter = room === null ? {} : { room };
  const filtersKey = JSON.stringify({ ...filters, ...roomFilter });
  // The change being previewed, and the contestants it is for: those picked,
  // or the one whose row it came from.
  const [bulk, setBulk] = useState<{ kind: BulkKind; ids: number[] } | null>(
    null,
  );
  const [readingTimes, setReadingTimes] = useState(false);
  const [undoing, setUndoing] = useState<number | null>(null);
  // The batch just applied, offered for undo above the list.
  const [lastBatch, setLastBatch] = useState<{
    id: number;
    count: number;
  } | null>(null);
  const [pickingList, setPickingList] = useState(false);
  const targets: BatchTargets = { by: 'user_ids', user_ids: bulk?.ids ?? [] };
  const startBulk = (kind: BulkKind) =>
    setBulk({ kind, ids: [...selected.keys()] });

  const refresh = () => {
    void announceChange('participants', { contest: contest.id });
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

  /** Opens the time change for the rows picked. A team picked from a list
      comes without its time, which says whether the change reopens it. */
  async function adjustSelected() {
    const rows = [...selected.values()];
    if (rows.every((row) => row.time !== undefined)) {
      setAdjusting(rows);
      return;
    }
    setReadingTimes(true);
    try {
      const timed = await fetchRosterRows(
        apiClient,
        contest.id,
        new Set(selected.keys()),
      );
      setAdjusting(rows.map((row) => timed.get(row.user_id) ?? row));
    } catch (error) {
      toast.error(errorMessage(error, t('admin.participants.loadFailed')));
    } finally {
      setReadingTimes(false);
    }
  }

  const disqualifyLabel = (row: RosterItem) =>
    row.disqualification
      ? t('contest.disqualification.reinstate')
      : t('contest.disqualification.disqualify');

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
      size: 252,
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
      size: 106,
      cell: ({ row }) => (
        <SeatCell
          contestId={contest.id}
          participant={row.original}
          participants={participants}
        />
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
      size: 182,
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          <Timestamp value={row.original.registered_at} />
        </span>
      ),
    },
    {
      id: 'actions',
      pinEnd: true,
      header: '',
      size: 76,
      cell: ({ row }) => (
        <div className="flex justify-end">
          <Button
            aria-label={disqualifyLabel(row.original)}
            title={disqualifyLabel(row.original)}
            variant="ghost"
            size="icon"
            className="h-7 w-7"
            onClick={() => setJudged(row.original)}
          >
            {row.original.disqualification ? (
              <Undo2 className="h-3.5 w-3.5" />
            ) : (
              <Ban className="h-3.5 w-3.5" />
            )}
          </Button>
          <Button
            aria-label={t('admin.participants.remove')}
            title={t('admin.participants.remove')}
            variant="ghost"
            size="icon"
            className="h-7 w-7 text-destructive hover:text-destructive"
            onClick={() =>
              setBulk({ kind: 'unenroll', ids: [row.original.user_id] })
            }
          >
            <UserMinus className="h-3.5 w-3.5" />
          </Button>
        </div>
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
            ...roomFilter,
          });
          for (const row of page.data) readRows.current.set(row.user_id, row);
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
            const cached = rosterRows();
            setSelected((prev) => {
              const next = new Map<number, RosterItem>();
              for (const id of ids) {
                const row =
                  prev.get(Number(id)) ??
                  readRows.current.get(Number(id)) ??
                  cached.get(Number(id));
                if (row) next.set(Number(id), row);
              }
              return next;
            });
          },
        }}
        rowLabel={(row) => row.username}
        layout="fixed"
        bulkActions={
          <>
            <Button
              size="sm"
              variant="outline"
              onClick={() => startBulk('move_room')}
            >
              <MapPin className="mr-1.5 h-3.5 w-3.5" />
              {t('admin.batch.action.move_room')}
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => startBulk('clear_seats')}
            >
              <Eraser className="mr-1.5 h-3.5 w-3.5" />
              {t('admin.batch.action.clear_seats')}
            </Button>
            <Button
              size="sm"
              variant="outline"
              disabled={readingTimes}
              onClick={() => void adjustSelected()}
            >
              <Clock className="mr-1.5 h-3.5 w-3.5" />
              {t('admin.participants.time.adjustSelected')}
            </Button>
            <Button
              size="sm"
              variant="outline"
              className="text-destructive hover:text-destructive"
              onClick={() => startBulk('unenroll')}
            >
              <UserMinus className="mr-1.5 h-3.5 w-3.5" />
              {t('admin.batch.action.unenroll')}
            </Button>
          </>
        }
        bulkBar={
          selected.size === 0 && lastBatch ? (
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
        toolbar={[
          // A contest in one room has nothing to pick between.
          rooms.named.length + (rooms.unroomed ? 1 : 0) > 1 && (
            <FilterDropdown
              key="room"
              icon={<MapPin className="h-4 w-4" />}
              value={
                room === null ? ANY_ROOM : room === '' ? NO_ROOM : `=${room}`
              }
              options={[
                { value: ANY_ROOM, label: t('admin.participants.filter.room') },
                ...rooms.named.map((name) => ({
                  value: `=${name}`,
                  label: name,
                })),
                ...(rooms.unroomed
                  ? [{ value: NO_ROOM, label: t('admin.seating.noRoom') }]
                  : []),
              ]}
              onChange={(next) =>
                setRoom(
                  next === ANY_ROOM
                    ? null
                    : next === NO_ROOM
                      ? ''
                      : next.slice(1),
                )
              }
            />
          ),
          ...ROSTER_FILTERS.map((key) => {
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
          }),
        ]}
        filtersActive={
          room !== null || ROSTER_FILTERS.some((key) => filters[key] != null)
        }
        onClearFilters={() => {
          setFilters({});
          setRoom(null);
        }}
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
      {judged && (
        <DisqualifyDialog
          key={judged.user_id}
          open
          onOpenChange={(open) => {
            if (!open) setJudged(null);
          }}
          contestId={contest.id}
          userId={judged.user_id}
          name={judged.display_name}
          current={judged.disqualification ?? null}
        />
      )}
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
        participants={participants}
        targets={targets}
        kind={bulk?.kind ?? null}
        onClose={() => setBulk(null)}
        onApplied={(batchId, count) => {
          // Whoever was changed is done with; the rest stay picked.
          setSelected((prev) => {
            const next = new Map(prev);
            for (const id of bulk?.ids ?? []) next.delete(id);
            return next;
          });
          toast.success(t('admin.batch.appliedToast', { count }));
          setLastBatch(batchId === null ? null : { id: batchId, count });
        }}
      />
      <UndoBatchDialog
        contestId={contest.id}
        participants={participants}
        batchId={undoing}
        onClose={() => setUndoing(null)}
        onUndone={() => setLastBatch(null)}
      />
      <SelectFromListDialog
        open={pickingList}
        onOpenChange={setPickingList}
        participants={participants}
        onSelect={(picked) =>
          setSelected(new Map(picked.map((p) => [p.user_id, p])))
        }
      />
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
      <PopoverContent
        align="start"
        aria-label={title}
        className="w-80 max-w-[calc(100vw-2rem)] p-0"
      >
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

const SEAT_FIELDS = ['room', 'seat', 'machine'] as const;
const NO_SEAT = { room: '', seat: '', machine: '' };

/** Where a participant sits: a room, a seat and a machine, edited in a popover. */
function SeatCell({
  contestId,
  participant,
  participants,
}: {
  contestId: number;
  participant: ParticipantItem;
  /** Everyone enrolled, to warn of a seat or machine another team has. */
  participants: readonly ParticipantItem[];
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const formId = useId();
  const [editing, setEditing] = useState(false);
  // What the editor opened with: only a field that differs from it is sent,
  // so a change someone else made to the rest meanwhile stays.
  const [opened, setOpened] = useState(NO_SEAT);
  const [draft, setDraft] = useState(NO_SEAT);
  const [saving, setSaving] = useState(false);

  const openChange = (next: boolean) => {
    if (next) {
      const now = {
        room: participant.room ?? '',
        seat: participant.seat ?? '',
        machine: participant.machine ?? '',
      };
      setOpened(now);
      setDraft(now);
    }
    setEditing(next);
  };
  const set = (field: keyof typeof NO_SEAT) => (value: string) =>
    setDraft((prev) => ({ ...prev, [field]: value }));
  const clashes = useMemo(
    () =>
      editing
        ? newSeatingIssues(
            readSeating(participants),
            readSeating(
              participants.map((p) =>
                p.user_id === participant.user_id ? { ...p, ...draft } : p,
              ),
            ),
          )
        : null,
    [editing, participants, participant.user_id, draft],
  );

  async function save() {
    const edited = SEAT_FIELDS.filter((f) => draft[f] !== opened[f]);
    if (edited.length === 0) {
      setEditing(false);
      return;
    }
    setSaving(true);
    const { error } = await apiClient.PUT(
      '/contests/{id}/participants/{user_id}/seat',
      {
        params: { path: { id: contestId, user_id: participant.user_id } },
        body: Object.fromEntries(
          edited.map((f) => [f, draft[f].trim() || null]),
        ),
      },
    );
    setSaving(false);
    if (error) {
      toast.error(errorMessage(error, t('admin.participants.seatSaveError')));
      return;
    }
    setEditing(false);
    void announceChange('participants', { contest: contestId });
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
            value={draft.room}
            onChange={(e) => set('room')(e.target.value)}
            maxLength={API_LIMITS.seatFieldMaxChars}
            className="h-8"
          />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor={`${formId}-seat`} className="text-xs">
            {t('admin.participants.seat')}
          </Label>
          <Input
            id={`${formId}-seat`}
            value={draft.seat}
            onChange={(e) => set('seat')(e.target.value)}
            maxLength={API_LIMITS.seatFieldMaxChars}
            className="h-8"
          />
        </div>
        <div className="col-span-2 space-y-1.5">
          <Label htmlFor={`${formId}-machine`} className="text-xs">
            {t('admin.participants.machine')}
          </Label>
          <Input
            id={`${formId}-machine`}
            value={draft.machine}
            onChange={(e) => set('machine')(e.target.value)}
            maxLength={API_LIMITS.seatFieldMaxChars}
            spellCheck={false}
            autoCapitalize="off"
            className="h-8 font-mono text-xs"
          />
        </div>
      </div>
      {clashes && <SeatWarning seating={clashes} />}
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
  const announceChange = useAnnounceChange();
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
    void announceChange('participants', { contest: contestId });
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

const NO_PROFILE: Record<ProfileField, string> = {
  organization: '',
  short_name: '',
  pronunciation: '',
};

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
  const announceChange = useAnnounceChange();
  const formId = useId();
  const [editing, setEditing] = useState(false);
  // What the editor opened with: only a field that differs from it is sent,
  // so a change someone else made to the rest meanwhile stays.
  const [opened, setOpened] = useState(NO_PROFILE);
  const [draft, setDraft] = useState(NO_PROFILE);
  const [saving, setSaving] = useState(false);

  const openChange = (next: boolean) => {
    if (next) {
      const now = {
        organization: participant.organization ?? '',
        short_name: participant.short_name ?? '',
        pronunciation: participant.pronunciation ?? '',
      };
      setOpened(now);
      setDraft(now);
    }
    setEditing(next);
  };

  async function save() {
    const edited = changedFields(opened, draft);
    if (Object.keys(edited).length === 0) {
      setEditing(false);
      return;
    }
    setSaving(true);
    const { error } = await apiClient.PUT(
      '/contests/{id}/participants/{user_id}/profile',
      {
        params: { path: { id: contestId, user_id: participant.user_id } },
        body: edited,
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
    void announceChange('participants', { contest: contestId });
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
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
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
  const filteredUsers = usersQuery.data ?? [];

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
          void announceChange('participants', { contest: contest.id }),
      })
    ) {
      return;
    }
    if (error && !isAlreadyDone(error)) {
      toast.error(errorMessage(error, t('toast.participant.addError')));
    } else {
      toast.success(t('toast.participant.added'));
      void announceChange('participants', { contest: contest.id });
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
      {filteredUsers.length >= ADDABLE_PAGE && (
        <p className="text-xs text-muted-foreground">
          {t('admin.participants.narrow', {
            shown: String(filteredUsers.length),
          })}
        </p>
      )}
    </div>
  );
}

// -- Main Dialog --

/**
 * What the dialog opens on: the participant list, the seating, or one of
 * the ways to change them. The list and the seating are views; adding,
 * importing and pictures are actions taken from them, each opened in place
 * with a way back.
 */
export type ParticipantsTab =
  | 'enrolled'
  | 'seats'
  | 'add'
  | 'import'
  | 'pictures';
type ParticipantsAction = Exclude<ParticipantsTab, 'enrolled' | 'seats'>;
type ParticipantsView = 'participants' | 'seating' | 'time' | 'batches';

const actionOf = (tab: ParticipantsTab): ParticipantsAction | null =>
  tab === 'enrolled' || tab === 'seats' ? null : tab;

const ACTION_TITLE = {
  add: 'admin.participants.action.add',
  import: 'admin.participants.action.importTeams',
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
      <Button variant="outline" size="sm" onClick={() => onPick('add')}>
        <UserPlus className="mr-1.5 h-4 w-4" />
        {t('admin.participants.action.add')}
      </Button>
      <Button size="sm" onClick={() => onPick('import')}>
        <Upload className="mr-1.5 h-4 w-4" />
        {t('admin.participants.action.importTeams')}
      </Button>
    </div>
  );
}

/** Saves the contest's seat plan as a sheet the team import reads back. */
function downloadSeatPlan(
  contestId: number,
  participants: readonly ParticipantItem[],
) {
  downloadCsv(
    {
      columns: ['username', 'display_name', 'room', 'seat', 'hostname'],
      rows: participants
        .filter((p) => !p.is_deleted)
        .map((p) => [
          p.username,
          p.display_name,
          p.room ?? '',
          p.seat ?? '',
          p.machine ?? '',
        ]),
    },
    `seats-contest-${contestId}.csv`,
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
  const [view, setView] = useState<ParticipantsView>(
    initialTab === 'seats' ? 'seating' : 'participants',
  );
  // What closing the dialog would lose of an import.
  const [hold, setHold] = useState<ImportHold>(null);
  const [confirm, confirmDialog] = useConfirmDialog();
  const requestOpenChange = (next: boolean) => {
    if (next || hold === null) {
      onOpenChange(next);
      return;
    }
    if (hold === 'running') {
      toast.info(t('admin.importTeams.waitToClose'), { id: 'import-running' });
      return;
    }
    confirm({
      title: t('users.create.closeUnsavedTitle'),
      description: t('users.create.closeUnsavedDesc'),
      confirmLabel: t('users.create.closeUnsaved'),
      destructive: true,
      onConfirm: () => {
        setHold(null);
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
      setView(initialTab === 'seats' ? 'seating' : 'participants');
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
              {/* The views of the contestants, left behind while an action
                  is open: the list, where they sit, and the logs of changes
                  to their time and to the list. */}
              {action === null && (
                <Tabs
                  value={view}
                  onValueChange={(next) => setView(next as ParticipantsView)}
                >
                  <TabsList className="h-auto shrink-0 flex-wrap justify-start">
                    <TabsTrigger
                      value="participants"
                      className="text-xs sm:text-sm"
                    >
                      <Users className="mr-1.5 h-3.5 w-3.5" />
                      {t('admin.participants.view.list')}
                    </TabsTrigger>
                    <TabsTrigger value="seating" className="text-xs sm:text-sm">
                      <Armchair className="mr-1.5 h-3.5 w-3.5" />
                      {t('admin.participants.view.seating')}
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
                  <TabsContent value="seating">
                    <SeatingTab
                      title={contest.title}
                      teams={participants.filter((p) => !p.is_deleted)}
                      onImport={() => setAction('import')}
                      onDownload={() =>
                        downloadSeatPlan(contest.id, participants)
                      }
                    />
                  </TabsContent>
                  <TabsContent value="time">
                    <TimeLogTab contestId={contest.id} />
                  </TabsContent>
                  <TabsContent value="batches">
                    <BatchHistoryTab
                      contestId={contest.id}
                      participants={participants}
                    />
                  </TabsContent>
                </Tabs>
              )}
              {action === 'add' && <AddParticipantsTab contest={contest} />}
              {/* The import stays mounted while a view or another action
                  shows, so its result (with created passwords) survives
                  going back to the list. */}
              <div hidden={action !== 'import'} className="h-full">
                <ImportTeams
                  contest={contest}
                  participants={participants}
                  onHold={setHold}
                  onShowSeating={() => {
                    setAction(null);
                    setView('seating');
                  }}
                />
              </div>
              {action === 'pictures' && (
                <PicturesTab contestId={contest.id} teams={participants} />
              )}
            </div>
          )}
        </QueryView>
      </DialogContent>
      {confirmDialog}
      <PasswordsLeaveGuard hold={hold} />
    </Dialog>
  );
}
