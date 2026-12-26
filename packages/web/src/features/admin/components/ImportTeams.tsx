import {
  type ApiClient,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { isAlreadyDone, useIdempotentRequest } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  Button,
  FileDropZone,
  PaginatedList,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Textarea,
} from '@broccoli/web-sdk/ui';
import { cn, downloadCsv } from '@broccoli/web-sdk/utils';
import {
  ArrowRight,
  CircleCheck,
  Download,
  FileSpreadsheet,
  Loader2,
  TriangleAlert,
} from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';

import { CountStrip } from '@/features/admin/components/CountStrip';
import { SeatingIssues } from '@/features/admin/components/SeatChart';
import { SeatingRooms } from '@/features/admin/components/SeatingTab';
import { readSeating, seatingProblemCount } from '@/features/admin/seat-plan';
import {
  type KnownAccount,
  type KnownParticipant,
  planTeamImport,
  type TeamAction,
  type TeamCredential,
  teamCredentials,
  type TeamField,
  type TeamImportPlan,
  teamImportRequests,
  type TeamRow,
} from '@/features/admin/team-import';
import type { ImportHold } from '@/features/user-management/components/PasswordsLeaveGuard';
import {
  BulkUsersError,
  bulkUsersProblem,
  joinMembers,
  parseTeamRoster,
  PROFILE_FIELDS,
  type RosterEntry,
  type RosterRename,
  seatsToAssign,
  type SkippedRosterRow,
  TEAM_COLUMNS,
} from '@/features/user-management/lib/bulk-users';
import { unsettledMessage } from '@/lib/idempotency-feedback';
import { readUtf8File } from '@/lib/utf8';

/** How many accounts one lookup names: a page of the user list. */
const LOOKUP_PAGE = 50;

/** Rows a table of the import shows per page. */
const PAGE = 50;

/** How many display names an import sets at once. */
const RENAME_CONCURRENCY = 8;

/** A contestant as the import reads and writes them back. */
export type ImportParticipant = KnownParticipant & {
  pronunciation?: string | null;
};

/** The accounts `usernames` name that exist, asked for a page at a time. */
async function fetchAccounts(
  apiClient: ApiClient,
  usernames: readonly string[],
): Promise<KnownAccount[]> {
  const accounts: KnownAccount[] = [];
  for (let at = 0; at < usernames.length; at += LOOKUP_PAGE) {
    const names = usernames.slice(at, at + LOOKUP_PAGE);
    const { data, error } = await apiClient.GET('/users/lookup', {
      params: {
        query: { usernames: names.join(','), per_page: names.length },
      },
    });
    if (error) throw error;
    accounts.push(...data);
  }
  return accounts;
}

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
      const rename = renames[next++]!;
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

/** The columns of a team sheet as a header writes them. */
const SHEET_COLUMNS = TEAM_COLUMNS.map((column) =>
  column === 'machine' ? 'hostname' : column,
);

/**
 * Saves the sheet to fill in: the contest's teams as they are, which the
 * import reads back, or two example rows for a contest with none.
 */
function downloadSheet(
  contestId: number,
  participants: readonly ImportParticipant[],
) {
  const teams = participants.filter((p) => !p.is_deleted);
  const rows =
    teams.length > 0
      ? teams.map((p) => [
          p.username,
          p.display_name,
          '',
          p.room ?? '',
          p.seat ?? '',
          p.machine ?? '',
          joinMembers(p.members ?? []),
          ...PROFILE_FIELDS.map((field) => p[field] ?? ''),
        ])
      : [
          [
            'team001',
            'Team One',
            '',
            'Hall A',
            'A01',
            'hall-a-01',
            'Alice Wang; Bob Li; Carol Zhao',
            'Example University',
            'EXU-1',
            '',
          ],
          [
            'team002',
            'Team Two',
            '',
            'Hall A',
            'A02',
            'hall-a-02',
            '',
            '',
            '',
            '',
          ],
        ];
  downloadCsv(
    { columns: SHEET_COLUMNS, rows },
    `teams-contest-${contestId}.csv`,
  );
}

/** Saves the sign-ins an import created, each with where its team sits. */
function downloadCredentials(
  contestId: number,
  credentials: readonly TeamCredential[],
) {
  downloadCsv(
    {
      columns: ['username', 'display_name', 'password', 'room', 'seat'],
      rows: credentials.map((c) => [
        c.username,
        c.display_name,
        c.password,
        c.room ?? '',
        c.seat ?? '',
      ]),
    },
    `contest-${contestId}-team-credentials.csv`,
    { verbatim: ['password'] },
  );
}

const ACTION_STYLE: Record<TeamAction, string> = {
  create:
    'border-emerald-600/30 bg-emerald-500/10 text-emerald-800 dark:text-emerald-300',
  enroll: 'border-sky-600/30 bg-sky-500/10 text-sky-800 dark:text-sky-300',
  enrolled: 'text-muted-foreground',
};

function seatText(
  place: { room: string | null; seat: string | null } | null,
  none: string,
) {
  if (!place) return none;
  if (place.room && place.seat) return `${place.room} · ${place.seat}`;
  return place.room || place.seat || none;
}

/** The teams of a plan, a row each: what happens to it and where it sits. */
function TeamsTable({ rows }: { rows: readonly TeamRow[] }) {
  const { t } = useTranslation();
  const none = t('admin.batch.noSeat');
  return (
    <div className="overflow-hidden rounded-md border [&_nav]:mt-0 [&_nav]:border-t [&_nav]:px-3 [&_nav]:py-2">
      <PaginatedList items={rows} pageSize={PAGE}>
        {(page) => (
          <div className="overflow-x-auto">
            <table className="w-full text-sm">
              <thead>
                <tr className={TABLE_HEAD_ROW}>
                  <th className={TABLE_HEAD_CELL}>
                    {t('admin.csvEnroll.row')}
                  </th>
                  <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
                  <th className={TABLE_HEAD_CELL}>{t('auth.displayName')}</th>
                  <th className={TABLE_HEAD_CELL}>
                    {t('admin.importTeams.col.action')}
                  </th>
                  <th className={TABLE_HEAD_CELL}>
                    {t('admin.participants.seat')}
                  </th>
                </tr>
              </thead>
              <tbody>
                {page.map((row) => {
                  const before = seatText(row.before, none);
                  const after = seatText(row.after, none);
                  return (
                    <tr key={row.entry.row} className="border-b last:border-0">
                      <td className="px-3 py-2 tabular-nums text-muted-foreground">
                        {row.entry.row}
                      </td>
                      <td className="whitespace-nowrap px-3 py-2 font-medium">
                        {row.entry.username}
                      </td>
                      <td className="min-w-40 px-3 py-2">
                        {row.renamedFrom !== undefined && (
                          <>
                            <span className="text-muted-foreground line-through">
                              {row.renamedFrom}
                            </span>{' '}
                          </>
                        )}
                        {row.display_name}
                      </td>
                      <td className="whitespace-nowrap px-3 py-2">
                        <span
                          className={cn(
                            'inline-flex rounded-md border px-1.5 py-0.5 text-xs font-medium',
                            ACTION_STYLE[row.action],
                          )}
                        >
                          {t(`admin.importTeams.action.${row.action}`)}
                        </span>
                      </td>
                      <td className="whitespace-nowrap px-3 py-2">
                        {row.before && before !== after ? (
                          <span className="inline-flex items-center gap-1.5">
                            <span className="text-muted-foreground">
                              {before}
                            </span>
                            <ArrowRight
                              aria-hidden
                              className="h-3.5 w-3.5 text-muted-foreground"
                            />
                            {after}
                          </span>
                        ) : (
                          <span
                            className={cn(
                              after === none && 'text-muted-foreground',
                            )}
                          >
                            {after}
                          </span>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </PaginatedList>
    </div>
  );
}

/** Rows the import leaves out or could not finish, with why. */
function NotedRows({
  rows,
}: {
  rows: readonly { row: number; username: string; note: string }[];
}) {
  const { t } = useTranslation();
  return (
    <div className="overflow-hidden rounded-md border [&_nav]:mt-0 [&_nav]:border-t [&_nav]:px-3 [&_nav]:py-2">
      <PaginatedList items={rows} pageSize={PAGE}>
        {(page) => (
          <table className="w-full text-sm">
            <thead>
              <tr className={TABLE_HEAD_ROW}>
                <th className={TABLE_HEAD_CELL}>{t('admin.csvEnroll.row')}</th>
                <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
                <th className={TABLE_HEAD_CELL}>{t('admin.csvEnroll.note')}</th>
              </tr>
            </thead>
            <tbody>
              {page.map((row) => (
                <tr key={row.row} className="border-b last:border-0">
                  <td className="px-3 py-2 tabular-nums text-muted-foreground">
                    {row.row}
                  </td>
                  <td className="px-3 py-2 font-medium">{row.username}</td>
                  <td className="px-3 py-2 text-muted-foreground">
                    {row.note}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </PaginatedList>
    </div>
  );
}

/** What an import did, as far as it got. */
interface ImportResult {
  credentials: TeamCredential[];
  enrolled: number;
  seated: number | null;
  renamed: number;
  /** Rows whose account or seat the import could not set, with why. */
  failed: { row: number; username: string; note: string }[];
  /** Why the import stopped before its end, when it did. */
  stopped: string | null;
  /** Whether an earlier attempt created accounts whose passwords are lost. */
  passwordsLost: boolean;
}

type Stage =
  | { at: 'input' }
  | { at: 'preview'; plan: TeamImportPlan }
  | { at: 'running'; plan: TeamImportPlan }
  | { at: 'done'; plan: TeamImportPlan; result: ImportResult };

/**
 * Sets a contest's teams up from one sheet: a row per team creates its
 * account if it has none, enrols it, names it, seats it and records its
 * machine and members. The sheet is previewed first, with the seating it
 * leads to, and the sign-ins of the accounts it creates are downloaded
 * after.
 */
export function ImportTeams({
  contest,
  participants,
  onHold,
  onShowSeating,
}: {
  contest: { id: number; title: string };
  participants: readonly ImportParticipant[];
  /** Told what closing the dialog would lose, whenever that changes. */
  onHold: (hold: ImportHold) => void;
  onShowSeating: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const sendIdempotent = useIdempotentRequest();
  const [stage, setStage] = useState<Stage>({ at: 'input' });
  const [fileName, setFileName] = useState('');
  const [pasting, setPasting] = useState(false);
  const [pasted, setPasted] = useState('');
  const [reading, setReading] = useState(false);
  const [errorMsg, setErrorMsg] = useState('');
  const [downloaded, setDownloaded] = useState(false);

  const refetchAffected = () => {
    void announceChange('participants', { contest: contest.id });
    void announceChange('users');
  };

  /** Reads `text` as a team sheet and works out what importing it does. */
  async function preview(text: string, name: string) {
    setErrorMsg('');
    setReading(true);
    try {
      const roster = parseTeamRoster(text);
      const accounts = await fetchAccounts(
        apiClient,
        roster.entries.map((entry) => entry.username),
      );
      setFileName(name);
      setStage({
        at: 'preview',
        plan: planTeamImport(roster, accounts, participants),
      });
    } catch (error) {
      setErrorMsg(
        error instanceof BulkUsersError
          ? t(bulkUsersProblem(error))
          : errorMessage(error, t('admin.importTeams.lookupFailed')),
      );
    } finally {
      setReading(false);
    }
  }

  async function readFile(files: File[]) {
    const file = files[0];
    if (!file) return;
    const text = await readUtf8File(file);
    if (text === null) {
      setErrorMsg(t('users.create.notUtf8'));
      return;
    }
    await preview(text, file.name);
  }

  async function run(plan: TeamImportPlan) {
    // Told here and at the end, not from an effect: the dialog must know
    // before the next key press whether closing loses passwords.
    onHold('running');
    setStage({ at: 'running', plan });
    setErrorMsg('');
    const result: ImportResult = {
      credentials: [],
      enrolled: 0,
      seated: null,
      renamed: 0,
      failed: [],
      stopped: null,
      passwordsLost: false,
    };
    const created: {
      username: string;
      display_name: string;
      password: string;
    }[] = [];
    const notFound = new Set<string>();
    for (const body of teamImportRequests(plan)) {
      const { data, error } = await sendIdempotent(
        { contestId: contest.id, body },
        (key) =>
          apiClient.POST('/contests/{id}/participants/bulk', {
            headers: { 'Idempotency-Key': key },
            params: { path: { id: contest.id } },
            body,
          }),
        // A request the network drops ends the import where it is, with the
        // accounts made before it.
      ).catch((error: unknown) => ({ data: undefined, error }));
      if (isAlreadyDone(error)) {
        // An earlier attempt made this request's accounts; its answer, with
        // their passwords, cannot be read again.
        result.passwordsLost ||= body.create_users.length > 0;
        continue;
      }
      const unsettled = unsettledMessage(error, t, {
        outcomeUnknownKey: 'admin.bulkParticipantsOutcomeUnknown',
      });
      if (unsettled || error || !data) {
        result.stopped =
          unsettled ?? errorMessage(error, t('admin.bulkParticipantsError'));
        break;
      }
      created.push(...data.created);
      result.enrolled += data.added.length + data.created.length;
      for (const name of data.not_found) notFound.add(name.toLowerCase());
    }
    result.credentials = teamCredentials(plan, created);

    if (!result.stopped) {
      const renameFailed = await applyRenames(apiClient, plan.renames);
      result.renamed = plan.renames.length - renameFailed.length;
      result.failed.push(
        ...renameFailed.map((r) => ({
          row: r.row,
          username: r.username,
          note: t('admin.importTeams.failed.rename'),
        })),
      );
      const entries = plan.roster.entries.filter(
        (e) => !notFound.has(e.username.toLowerCase()),
      );
      result.failed.push(
        ...plan.roster.entries
          .filter((e) => notFound.has(e.username.toLowerCase()))
          .map((e) => ({
            row: e.row,
            username: e.username,
            note: t('admin.csvEnroll.noAccount'),
          })),
      );
      if (plan.roster.hasSeats && entries.length > 0) {
        const seats = await setSeats(entries);
        if (seats === null) {
          result.stopped = t('admin.importTeams.seatsFailed');
        } else {
          result.seated = seats;
        }
      }
    }
    result.failed.sort((a, b) => a.row - b.row);
    setDownloaded(false);
    onHold(result.credentials.length > 0 ? 'unsaved' : null);
    setStage({ at: 'done', plan, result });
    refetchAffected();
    if (result.stopped) toast.error(result.stopped);
    else toast.success(t('admin.importTeams.done'));
  }

  /** Seats `entries`, and answers how many it seated, or null on failure. */
  async function setSeats(entries: RosterEntry[]): Promise<number | null> {
    const { data, error } = await apiClient
      .PUT('/contests/{id}/participants/seats', {
        params: { path: { id: contest.id } },
        body: { seats: seatsToAssign(entries) },
      })
      .catch((error: unknown) => ({ data: undefined, error }));
    if (error || !data) {
      setErrorMsg(errorMessage(error, t('admin.seats.error')));
      return null;
    }
    return data.updated;
  }

  const reasonNote: Record<SkippedRosterRow['reason'], string> = {
    extraCells: t('admin.importTeams.skip.extraCells'),
    invalid: t('admin.csvEnroll.invalid'),
    invalidName: t('admin.csvEnroll.invalidName'),
    invalidPassword: t('admin.bulkParticipantsInvalidPassword'),
    invalidSeat: t('admin.importTeams.skip.seat'),
    invalidMachine: t('admin.importTeams.skip.machine'),
    invalidMembers: t('admin.csvEnroll.invalidMembers'),
    invalidProfile: t('admin.csvEnroll.invalidProfile'),
    duplicate: t('admin.csvEnroll.duplicate'),
  };

  const error = errorMsg && (
    <div
      role="alert"
      className="rounded-md border border-destructive/20 bg-destructive/10 px-3 py-2 text-sm text-destructive"
    >
      {errorMsg}
    </div>
  );

  if (stage.at === 'input') {
    return (
      <div className="space-y-3">
        <FileDropZone
          accept=".csv,.json,text/csv,application/json"
          aria-label={t('admin.importTeams.drop')}
          disabled={reading}
          onFilesSelected={(files) => void readFile(files)}
          className="py-10"
        >
          {reading ? (
            <Loader2 aria-hidden className="h-6 w-6 animate-spin" />
          ) : (
            <FileSpreadsheet aria-hidden className="h-6 w-6" />
          )}
          <span className="font-medium text-foreground">
            {t('admin.importTeams.drop')}
          </span>
          <span className="text-xs">{t('admin.importTeams.dropHint')}</span>
        </FileDropZone>
        {error}
        <div className="space-y-1.5 text-sm">
          <p className="text-muted-foreground">
            {t('admin.importTeams.columns')}
          </p>
          <ul className="flex flex-wrap gap-1">
            {SHEET_COLUMNS.map((column) => (
              <li
                key={column}
                className={cn(
                  'rounded border px-1.5 py-0.5 font-mono text-xs',
                  column === 'username'
                    ? 'border-primary/40 bg-primary/10'
                    : 'bg-muted/40',
                )}
              >
                {column}
              </li>
            ))}
          </ul>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            size="sm"
            onClick={() => downloadSheet(contest.id, participants)}
          >
            <Download className="mr-1.5 h-4 w-4" />
            {participants.some((p) => !p.is_deleted)
              ? t('admin.importTeams.sheetCurrent')
              : t('admin.importTeams.sheetExample')}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            aria-expanded={pasting}
            onClick={() => setPasting((open) => !open)}
          >
            {t('admin.importTeams.paste')}
          </Button>
        </div>
        {pasting && (
          <div className="space-y-2">
            <Textarea
              aria-label={t('admin.importTeams.paste')}
              value={pasted}
              onChange={(e) => setPasted(e.target.value)}
              rows={8}
              className="font-mono text-xs"
              placeholder={t('admin.importTeams.pastePlaceholder')}
            />
            <Button
              size="sm"
              disabled={reading || !pasted.trim()}
              onClick={() => void preview(pasted, '')}
            >
              {t('admin.bulkParticipantsPreview')}
            </Button>
          </div>
        )}
      </div>
    );
  }

  const { plan } = stage;
  const { roster, counts } = plan;

  if (stage.at === 'done') {
    const { result } = stage;
    return (
      <div className="space-y-3">
        {result.stopped ? (
          <div
            role="alert"
            className="flex items-start gap-2 rounded-md border border-destructive/20 bg-destructive/10 px-3 py-2 text-sm text-destructive"
          >
            <TriangleAlert aria-hidden className="mt-0.5 h-4 w-4 shrink-0" />
            <span>
              {t('admin.importTeams.stopped', { reason: result.stopped })}
            </span>
          </div>
        ) : (
          <p
            role="status"
            className="flex items-center gap-2 text-sm font-semibold"
          >
            <CircleCheck
              aria-hidden
              className="h-4 w-4 text-emerald-600 dark:text-emerald-400"
            />
            {t('admin.importTeams.done')}
          </p>
        )}
        <CountStrip
          cells={[
            {
              label: t('admin.importTeams.count.created'),
              value: result.credentials.length,
            },
            {
              label: t('admin.importTeams.count.enrolled'),
              value: result.enrolled,
            },
            {
              label: t('admin.importTeams.count.seated'),
              value: result.seated ?? 0,
            },
            {
              label: t('admin.importTeams.count.failed'),
              value: result.failed.length,
              warn: result.failed.length > 0,
            },
          ]}
        />
        {result.passwordsLost && (
          <p className="rounded-md border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-sm text-amber-900 dark:text-amber-200">
            {t('admin.bulkParticipantsAlreadyDoneDesc')}
          </p>
        )}
        {result.credentials.length > 0 && (
          <div
            className={cn(
              'flex flex-wrap items-center gap-3 rounded-md border px-3 py-2.5',
              !downloaded && 'border-primary/50 bg-primary/5',
            )}
          >
            <div className="min-w-0 flex-1 text-sm">
              <p className="font-semibold">
                {t('admin.importTeams.credentials', {
                  count: result.credentials.length,
                })}
              </p>
              <p className="text-muted-foreground">
                {downloaded
                  ? t('admin.importTeams.credentialsSaved')
                  : t('admin.importTeams.credentialsHint')}
              </p>
            </div>
            <Button
              variant={downloaded ? 'outline' : 'default'}
              onClick={() => {
                downloadCredentials(contest.id, result.credentials);
                setDownloaded(true);
                onHold(null);
              }}
            >
              <Download className="mr-1.5 h-4 w-4" />
              {t('users.create.download')}
            </Button>
          </div>
        )}
        {error}
        {result.failed.length > 0 && <NotedRows rows={result.failed} />}
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" onClick={onShowSeating}>
            {t('admin.importTeams.showSeating')}
          </Button>
          <Button
            variant="ghost"
            disabled={result.credentials.length > 0 && !downloaded}
            onClick={() => {
              setStage({ at: 'input' });
              setPasted('');
              setErrorMsg('');
            }}
          >
            {t('admin.importTeams.another')}
          </Button>
        </div>
      </div>
    );
  }

  const running = stage.at === 'running';
  const problems = seatingProblemCount(readSeating(plan.seating));
  const changes =
    counts.create + counts.enroll + plan.renames.length > 0 ||
    (roster.hasSeats && roster.entries.length > 0);
  const fieldName: Record<TeamField, string> = {
    seat: t('admin.importTeams.field.seat'),
    machine: t('admin.importTeams.field.machine'),
    members: t('admin.importTeams.field.members'),
    organization: t('admin.importTeams.field.organization'),
    short_name: t('admin.importTeams.field.short_name'),
    pronunciation: t('admin.importTeams.field.pronunciation'),
  };
  // What the sheet erases leads, since nothing brings it back.
  const erases = plan.cleared.map(({ field, count }) =>
    t('admin.importTeams.note.clears', { field: fieldName[field], count }),
  );
  const notes = [
    roster.headerless &&
      roster.entries.some((entry) => entry.password !== undefined) &&
      t('admin.importTeams.note.headerless'),
    roster.ignoredColumns.length > 0 &&
      t('admin.importTeams.note.ignored', {
        columns: format.list(roster.ignoredColumns),
      }),
    plan.passwordsGenerated > 0 &&
      t('admin.importTeams.note.generated', { count: plan.passwordsGenerated }),
    plan.passwordsIgnored.length > 0 &&
      t('admin.importTeams.note.passwordKept', {
        count: plan.passwordsIgnored.length,
      }),
    plan.renames.length > 0 &&
      t('admin.importTeams.note.renamed', { count: plan.renames.length }),
    plan.moved > 0 && t('admin.importTeams.note.moved', { count: plan.moved }),
    ...plan.changed.map(({ field, count }) =>
      t('admin.importTeams.note.changes', { field: fieldName[field], count }),
    ),
    !roster.hasSeats && t('admin.importTeams.note.noSeats'),
  ].filter((note): note is string => Boolean(note));

  return (
    <div className="flex min-h-full flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <FileSpreadsheet
          aria-hidden
          className="h-4 w-4 text-muted-foreground"
        />
        <span className="min-w-0 truncate font-medium">
          {fileName || t('admin.importTeams.pastedSheet')}
        </span>
        <Button
          variant="ghost"
          size="sm"
          disabled={running}
          onClick={() => {
            setStage({ at: 'input' });
            setErrorMsg('');
          }}
        >
          {t('admin.importTeams.change')}
        </Button>
      </div>
      <CountStrip
        cells={[
          { label: t('admin.importTeams.count.create'), value: counts.create },
          { label: t('admin.importTeams.count.enroll'), value: counts.enroll },
          {
            label: t('admin.bulkParticipantsAlreadyEnrolled'),
            value: counts.enrolled,
          },
          {
            label: t('admin.csvEnroll.skipped'),
            value: roster.skipped.length,
            warn: roster.skipped.length > 0,
          },
        ]}
      />
      {erases.length + notes.length > 0 && (
        <ul className="list-disc space-y-0.5 pl-5 text-sm text-muted-foreground">
          {erases.map((note) => (
            <li
              key={note}
              className="font-medium text-amber-800 dark:text-amber-300"
            >
              {note}
            </li>
          ))}
          {notes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
      )}
      <SeatingIssues seating={readSeating(plan.seating)} />
      {error}
      <Tabs defaultValue="teams">
        <TabsList>
          <TabsTrigger value="teams">
            {t('admin.importTeams.tab.teams', { count: plan.rows.length })}
          </TabsTrigger>
          <TabsTrigger value="chart">
            {t('admin.importTeams.tab.chart')}
            {problems > 0 && (
              <TriangleAlert
                aria-hidden
                className="ml-1.5 h-3.5 w-3.5 text-amber-600 dark:text-amber-400"
              />
            )}
          </TabsTrigger>
          {roster.skipped.length > 0 && (
            <TabsTrigger value="skipped">
              {t('admin.importTeams.tab.skipped', {
                count: roster.skipped.length,
              })}
            </TabsTrigger>
          )}
        </TabsList>
        <TabsContent value="teams">
          <TeamsTable rows={plan.rows} />
        </TabsContent>
        <TabsContent value="chart">
          <SeatingRooms
            teams={plan.seating}
            title={contest.title}
            summary={false}
            empty={
              <p className="rounded-md border border-dashed px-4 py-6 text-sm text-muted-foreground">
                {t('admin.importTeams.note.noSeats')}
              </p>
            }
          />
        </TabsContent>
        <TabsContent value="skipped">
          <NotedRows
            rows={roster.skipped.map((row) => ({
              row: row.row,
              username: row.username,
              note: reasonNote[row.reason],
            }))}
          />
        </TabsContent>
      </Tabs>
      <div className="sticky bottom-0 -mx-0.5 mt-auto flex flex-wrap items-center justify-end gap-2 border-t bg-background px-0.5 py-3">
        <Button
          variant="outline"
          disabled={running}
          onClick={() => setStage({ at: 'input' })}
        >
          {t('common.cancel')}
        </Button>
        <Button disabled={running || !changes} onClick={() => void run(plan)}>
          {running && <Loader2 className="mr-1.5 h-4 w-4 animate-spin" />}
          {running
            ? t('admin.importTeams.running')
            : t('admin.importTeams.confirm', { count: plan.rows.length })}
        </Button>
      </div>
    </div>
  );
}
