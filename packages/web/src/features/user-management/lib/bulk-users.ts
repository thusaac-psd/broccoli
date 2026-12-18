export type ParsedBulkUser = {
  username: string;
  display_name: string;
  password?: string;
};

/** Why a bulk user list was refused, as the key of its message. */
export type BulkUsersProblem =
  | 'admin.bulkParticipantsError'
  | 'admin.bulkParticipantsInvalidJson'
  | 'admin.bulkParticipantsInvalidUsername'
  | 'admin.bulkParticipantsInvalidPassword'
  | 'admin.bulkParticipantsInvalidDisplayName'
  | 'admin.bulkParticipantsDuplicate'
  | 'admin.bulkParticipantsEmpty'
  | 'users.create.tooMany'
  | 'users.create.csvTooManyFields'
  | 'users.create.csvUnclosedQuote';

/** A bulk user list that cannot be imported. */
export class BulkUsersError extends Error {
  readonly key: BulkUsersProblem;

  constructor(key: BulkUsersProblem) {
    super(key);
    this.name = 'BulkUsersError';
    this.key = key;
  }
}

/** The message key for a failure to read a bulk user list. */
export function bulkUsersProblem(error: unknown): BulkUsersProblem {
  return error instanceof BulkUsersError
    ? error.key
    : 'admin.bulkParticipantsInvalidJson';
}

/** Whether `username` is one an account can have. */
function isValidUsername(username: string): boolean {
  return username.length <= 32 && /^[A-Za-z0-9_]+$/.test(username);
}

/** Whether `name`, trimmed, is a display name an account can have. */
function isValidDisplayName(name: string): boolean {
  return [...name].length <= 64 && !/[\p{Cc}\uFFFD]/u.test(name);
}

export function normalizeBulkUsers(input: unknown): ParsedBulkUser[] {
  if (!Array.isArray(input)) {
    throw new BulkUsersError('admin.bulkParticipantsInvalidJson');
  }

  const users: ParsedBulkUser[] = [];
  const seen = new Set<string>();

  for (const item of input) {
    let username = '';
    let displayName: unknown;
    let password: string | undefined;

    if (typeof item === 'string') {
      username = item.trim();
    } else if (item && typeof item === 'object') {
      const record = item as {
        username?: unknown;
        display_name?: unknown;
        password?: unknown;
      };
      username =
        typeof record.username === 'string' ? record.username.trim() : '';
      displayName = record.display_name;
      if (record.password != null && typeof record.password !== 'string') {
        throw new BulkUsersError('admin.bulkParticipantsInvalidPassword');
      }
      if (typeof record.password === 'string') {
        password = record.password;
      }
    }

    if (!username) {
      throw new BulkUsersError('admin.bulkParticipantsInvalidUsername');
    }

    if (!isValidUsername(username)) {
      throw new BulkUsersError('admin.bulkParticipantsInvalidUsername');
    }

    if (password !== undefined && !isValidPassword(password)) {
      throw new BulkUsersError('admin.bulkParticipantsInvalidPassword');
    }

    if (displayName != null && typeof displayName !== 'string') {
      throw new BulkUsersError('admin.bulkParticipantsInvalidDisplayName');
    }
    const name =
      (typeof displayName === 'string' ? displayName.trim() : '') || username;
    if (!isValidDisplayName(name)) {
      throw new BulkUsersError('admin.bulkParticipantsInvalidDisplayName');
    }

    const key = username.toLowerCase();
    if (seen.has(key)) {
      throw new BulkUsersError('admin.bulkParticipantsDuplicate');
    }
    seen.add(key);

    users.push({ username, display_name: name, password });
  }

  if (users.length === 0) {
    throw new BulkUsersError('admin.bulkParticipantsEmpty');
  }

  return users;
}

/** The most users one import reads, CSV or JSON. */
export const IMPORT_MAX_USERS = 10_000;

/**
 * The most users one request of an import sends. The server takes at most
 * `BULK_CREATE_USERS_MAX` (1,000) per request, so a batch stays under it.
 */
export const IMPORT_BATCH_SIZE = 500;

/**
 * A team's profile, as a roster's columns and the server name it: where it
 * comes from, its name for tight columns, and how to say it.
 */
export const PROFILE_FIELDS = [
  'organization',
  'short_name',
  'pronunciation',
] as const;

export type ProfileField = (typeof PROFILE_FIELDS)[number];

/** The longest each profile field may be, as the server limits them. */
export const PROFILE_MAX_CHARS: Record<ProfileField, number> = {
  organization: 128,
  short_name: 32,
  pronunciation: 128,
};

/** Whether `value` is a profile field `field` can hold. */
export function isValidProfileField(
  field: ProfileField,
  value: string,
): boolean {
  return (
    [...value].length <= PROFILE_MAX_CHARS[field] && !/\p{Cc}/u.test(value)
  );
}

/** The columns a CSV roster of new accounts may name in its header. */
const CSV_COLUMNS = ['username', 'display_name', 'password'] as const;

/**
 * The columns a roster of teams in a contest may name: an account's, where
 * the team sits, the hostname of its machine, and who it is. The user import
 * reads only the account's, since the rest belong to a contest.
 */
export const TEAM_COLUMNS = [
  ...CSV_COLUMNS,
  'room',
  'seat',
  'machine',
  'members',
  ...PROFILE_FIELDS,
] as const;

/** Other names a header may give a column: a venue's sheet says `hostname`. */
const COLUMN_ALIASES: Record<string, string> = { hostname: 'machine' };

/** A header cell as the column it names: case, spaces and hyphens aside. */
function columnName(header: string): string {
  const name = header
    .trim()
    .toLowerCase()
    .replace(/[\s-]+/g, '_');
  return COLUMN_ALIASES[name] ?? name;
}

/** The longest a room, a seat or a machine's hostname may be, as the server
    limits them. */
export const SEAT_FIELD_MAX_CHARS = 64;

/** Whether `value` is a room or a seat a contestant can have. */
function isValidSeatField(value: string): boolean {
  return [...value].length <= SEAT_FIELD_MAX_CHARS && !/\p{Cc}/u.test(value);
}

/** Whether `value` is a hostname a machine can have. */
function isValidMachine(value: string): boolean {
  return (
    value.length <= SEAT_FIELD_MAX_CHARS && /^[A-Za-z0-9._-]+$/.test(value)
  );
}

/** Whether `password` is one an account can have: 8 to 128 bytes. */
function isValidPassword(password: string): boolean {
  const bytes = new TextEncoder().encode(password).length;
  return bytes >= 8 && bytes <= 128;
}

/** The most members one contestant may list (`MEMBERS_MAX` on the server). */
export const MEMBERS_MAX = 10;

/**
 * The names a `members` cell lists, in order: split on semicolons, the
 * Chinese enumeration comma or vertical bars, each trimmed, blanks dropped.
 * A plain comma is no separator, since a CSV field holds one only quoted and
 * an English name may carry one ("Wang, Alice").
 */
export function splitMembers(cell: string): string[] {
  return cell
    .split(/[;；、|｜]/u)
    .map((name) => name.trim())
    .filter((name) => name !== '');
}

/**
 * Members as a `members` cell writes them, the form `splitMembers` reads
 * back: in a roster CSV and in the field that edits them.
 */
export function joinMembers(names: readonly string[]): string {
  // The roster's own separator, read back by `splitMembers`: data, not a
  // list for reading.
  // eslint-disable-next-line no-restricted-syntax
  return names.join('; ');
}

/** Whether `names` are members a contestant can have. */
function isValidMembers(names: readonly string[]): boolean {
  return names.length <= MEMBERS_MAX && names.every(isValidDisplayName);
}

/**
 * The records of RFC 4180 CSV `text`: fields split on commas, a quoted field
 * may hold commas, newlines and doubled quotes, lines end in LF or CRLF, a
 * leading byte-order mark is dropped, and blank lines are skipped.
 */
function csvRecords(text: string): string[][] {
  const records: string[][] = [];
  let record: string[] = [];
  let field = '';
  let quoted = false;
  let i = text.startsWith('\uFEFF') ? 1 : 0;
  const endRecord = () => {
    record.push(field);
    if (record.length > 1 || record[0] !== '') records.push(record);
    record = [];
    field = '';
  };
  for (; i < text.length; i += 1) {
    const c = text[i];
    if (quoted) {
      if (c !== '"') field += c;
      else if (text[i + 1] === '"') {
        field += '"';
        i += 1;
      } else quoted = false;
    } else if (c === '"') quoted = true;
    else if (c === ',') {
      record.push(field);
      field = '';
    } else if (c === '\n') endRecord();
    else if (c !== '\r') field += c;
  }
  if (quoted) throw new BulkUsersError('users.create.csvUnclosedQuote');
  endRecord();
  return records;
}

/** A roster as its columns and rows, whatever it was written in. */
interface RosterTable {
  columns: readonly string[];
  rows: { row: number; fields: string[] }[];
  /** The header's columns that are not read, as the header writes them. */
  ignoredColumns: string[];
}

/**
 * A CSV roster's columns and data records, each with its spreadsheet row
 * number. A first row with a `username` field is a header naming the
 * columns in any order and case; without one the columns are `defaults` in
 * that order. A column not in
 * `allowed` is not read and is named in `ignoredColumns`, so a venue's own
 * sheet imports as it is and whoever imports it sees what was left out.
 */
function csvRoster(
  text: string,
  allowed: readonly string[] = CSV_COLUMNS,
  defaults: readonly string[] = CSV_COLUMNS,
): RosterTable {
  const records = csvRecords(text);
  let columns: readonly string[] = defaults;
  let first = 1;
  const ignoredColumns: string[] = [];
  if (records[0]?.some((cell) => columnName(cell) === 'username')) {
    const header = records.shift()!;
    first = 2;
    columns = header.map((cell) => {
      const name = columnName(cell);
      if (allowed.includes(name)) return name;
      if (cell.trim()) ignoredColumns.push(cell.trim());
      return '';
    });
  }
  return {
    columns,
    rows: records.map((fields, index) => ({ row: first + index, fields })),
    ignoredColumns,
  };
}

/**
 * A JSON roster as a table: an array of usernames or of objects whose keys
 * are the columns. A `members` array reads as the cell that lists them.
 */
function jsonRoster(text: string, allowed: readonly string[]): RosterTable {
  let input: unknown;
  try {
    input = JSON.parse(text);
  } catch {
    throw new BulkUsersError('admin.bulkParticipantsInvalidJson');
  }
  if (!Array.isArray(input)) {
    throw new BulkUsersError('admin.bulkParticipantsInvalidJson');
  }
  const columns: string[] = ['username'];
  const ignored = new Set<string>();
  const rows = input.map((item: unknown, index) => {
    const fields: string[] = [];
    const record: Record<string, unknown> =
      typeof item === 'string'
        ? { username: item }
        : item && typeof item === 'object'
          ? (item as Record<string, unknown>)
          : {};
    for (const [key, value] of Object.entries(record)) {
      const name = columnName(key);
      if (!allowed.includes(name)) {
        ignored.add(key);
        continue;
      }
      let at = columns.indexOf(name);
      if (at < 0) at = columns.push(name) - 1;
      fields[at] = Array.isArray(value)
        ? joinMembers(value.map(String))
        : value == null
          ? ''
          : String(value);
    }
    return { row: index + 1, fields: Array.from(fields, (f) => f ?? '') };
  });
  return { columns, rows, ignoredColumns: [...ignored] };
}

/**
 * A CSV roster as the records `normalizeBulkUsers` reads (see `csvRoster`
 * for its columns). An empty field is left out.
 */
function csvUsers(text: string): {
  users: unknown[];
  ignoredColumns: string[];
} {
  const { columns, rows, ignoredColumns } = csvRoster(text);
  const users = rows.map(({ fields }) => {
    if (fields.length > columns.length) {
      throw new BulkUsersError('users.create.csvTooManyFields');
    }
    const user: Record<string, string> = {};
    fields.forEach((value, index) => {
      const column = columns[index];
      if (value !== '' && column) user[column] = value;
    });
    return user;
  });
  return { users, ignoredColumns };
}

/** Whether roster text is JSON: it starts with `[`, a byte-order mark aside. */
function isJsonRoster(text: string): boolean {
  return text
    .replace(/^\uFEFF/, '')
    .trimStart()
    .startsWith('[');
}

/**
 * A roster of accounts as typed or read from a file: JSON when it starts
 * with `[`, otherwise CSV. At most `IMPORT_MAX_USERS` users. A CSV column
 * that is not an account's (a room, a seat, a team's members) is left out
 * and named, so the sheet that sets up a contest also creates its accounts.
 */
export function readUserList(text: string): {
  users: ParsedBulkUser[];
  ignoredColumns: string[];
} {
  const { users: input, ignoredColumns } = isJsonRoster(text)
    ? {
        users: JSON.parse(text.replace(/^\uFEFF/, '')) as unknown,
        ignoredColumns: [],
      }
    : csvUsers(text);
  if (Array.isArray(input) && input.length > IMPORT_MAX_USERS) {
    throw new BulkUsersError('users.create.tooMany');
  }
  return { users: normalizeBulkUsers(input), ignoredColumns };
}

/** The accounts of `readUserList`. */
export function parseUserList(text: string): ParsedBulkUser[] {
  return readUserList(text).users;
}

/** `users` in the batches an import sends, one request each, in order. */
export function importBatches<T>(users: readonly T[]): T[][] {
  const batches: T[][] = [];
  for (let start = 0; start < users.length; start += IMPORT_BATCH_SIZE) {
    batches.push(users.slice(start, start + IMPORT_BATCH_SIZE));
  }
  return batches;
}

/**
 * A roster row to enrol: its spreadsheet row number and username, the
 * display name it gives the account, and, when the roster has seat columns,
 * where the contestant sits (blank as null).
 */
export interface RosterEntry {
  row: number;
  username: string;
  /** Trimmed; left out when the roster has no such column or it is blank. */
  display_name?: string;
  /** The password a new account takes; left out when the roster gives none. */
  password?: string;
  /** Blank as null; left out (undefined) when the roster has no such column. */
  room?: string | null;
  seat?: string | null;
  /** The hostname of the team's machine, as `room` and `seat` are read. */
  machine?: string | null;
  /** The team's members (`splitMembers`); left out when the roster has no such column. */
  members?: string[];
  /** The team's profile, blank as null; each left out when the roster has no such column. */
  organization?: string | null;
  short_name?: string | null;
  pronunciation?: string | null;
}

/** A roster row left out of an enrolment, and why. */
export interface SkippedRosterRow extends RosterEntry {
  reason:
    | 'invalid'
    | 'invalidName'
    | 'invalidPassword'
    | 'invalidSeat'
    | 'invalidMachine'
    | 'invalidMembers'
    | 'invalidProfile'
    | 'duplicate';
}

/** A CSV roster read for enrolment. */
export interface EnrollmentRoster {
  entries: RosterEntry[];
  skipped: SkippedRosterRow[];
  /** Whether the roster names a `room`, `seat`, `machine`, `members` or
      profile column. */
  hasSeats: boolean;
  /** The header's columns that were not read, as it writes them. */
  ignoredColumns: string[];
}

/**
 * A roster of teams, the one file that sets a contest up: each row an
 * account by username, the name and password it takes if it is new, where
 * the team sits, its machine, its members and its profile. CSV, or JSON
 * when it starts with `[`. A row whose username, display name, password,
 * seat, machine, members or profile no account or contestant can have, or
 * that repeats an earlier row's username, is skipped and named rather than
 * refusing the roster. At most `IMPORT_MAX_USERS` rows.
 */
export function parseTeamRoster(text: string): EnrollmentRoster {
  const table = isJsonRoster(text)
    ? jsonRoster(text.replace(/^\uFEFF/, ''), TEAM_COLUMNS)
    : csvRoster(text, TEAM_COLUMNS, CSV_COLUMNS);
  return readRoster(table, { names: true, passwords: true });
}

function readRoster(
  { columns, rows, ignoredColumns }: RosterTable,
  read: { names: boolean; passwords: boolean },
): EnrollmentRoster {
  if (rows.length > IMPORT_MAX_USERS) {
    throw new BulkUsersError('users.create.tooMany');
  }
  if (rows.length === 0) {
    throw new BulkUsersError('admin.bulkParticipantsEmpty');
  }
  const column = columns.indexOf('username');
  const nameColumn = read.names ? columns.indexOf('display_name') : -1;
  const passwordColumn = read.passwords ? columns.indexOf('password') : -1;
  const roomColumn = columns.indexOf('room');
  const seatColumn = columns.indexOf('seat');
  const machineColumn = columns.indexOf('machine');
  const membersColumn = columns.indexOf('members');
  const profileColumns = PROFILE_FIELDS.map(
    (field) => [field, columns.indexOf(field)] as const,
  ).filter(([, index]) => index >= 0);
  const hasSeats =
    roomColumn >= 0 ||
    seatColumn >= 0 ||
    machineColumn >= 0 ||
    membersColumn >= 0 ||
    profileColumns.length > 0;
  const cell = (fields: string[], index: number) =>
    (fields[index] ?? '').trim() || null;
  const entries: RosterEntry[] = [];
  const skipped: SkippedRosterRow[] = [];
  const seen = new Set<string>();
  for (const { row, fields } of rows) {
    const username = (fields[column] ?? '').trim();
    const key = username.toLowerCase();
    const displayName = nameColumn >= 0 ? cell(fields, nameColumn) : null;
    // A password is taken character for character, never trimmed.
    const password = (passwordColumn >= 0 && fields[passwordColumn]) || null;
    const room = cell(fields, roomColumn);
    const seat = cell(fields, seatColumn);
    const machine = cell(fields, machineColumn);
    const members =
      membersColumn >= 0 ? splitMembers(fields[membersColumn] ?? '') : null;
    const profile = Object.fromEntries(
      profileColumns.map(([field, index]) => [field, cell(fields, index)]),
    ) as Partial<Record<ProfileField, string | null>>;
    const profileValid = profileColumns.every(([field]) => {
      const value = profile[field];
      return value == null || isValidProfileField(field, value);
    });
    if (!username || !isValidUsername(username)) {
      skipped.push({ row, username, reason: 'invalid' });
    } else if (displayName !== null && !isValidDisplayName(displayName)) {
      skipped.push({ row, username, reason: 'invalidName' });
    } else if (password !== null && !isValidPassword(password)) {
      skipped.push({ row, username, reason: 'invalidPassword' });
    } else if (
      (room !== null && !isValidSeatField(room)) ||
      (seat !== null && !isValidSeatField(seat))
    ) {
      skipped.push({ row, username, reason: 'invalidSeat' });
    } else if (machine !== null && !isValidMachine(machine)) {
      skipped.push({ row, username, reason: 'invalidMachine' });
    } else if (members !== null && !isValidMembers(members)) {
      skipped.push({ row, username, reason: 'invalidMembers' });
    } else if (!profileValid) {
      skipped.push({ row, username, reason: 'invalidProfile' });
    } else if (seen.has(key)) {
      skipped.push({ row, username, reason: 'duplicate' });
    } else {
      seen.add(key);
      entries.push({
        row,
        username,
        ...(displayName !== null && { display_name: displayName }),
        ...(password !== null && { password }),
        ...(roomColumn >= 0 && { room }),
        ...(seatColumn >= 0 && { seat }),
        ...(machineColumn >= 0 && { machine }),
        ...(members !== null && { members }),
        ...profile,
      });
    }
  }
  return { entries, skipped, hasSeats, ignoredColumns };
}

/**
 * The seats to send for `entries`: a room, seat, machine, members or profile field
 * the roster has no column for keeps what the contestant has in `current`
 * (none for one not yet enrolled), so a plan of only seats leaves the rest
 * alone.
 */
export function seatsToAssign(
  entries: readonly RosterEntry[],
  current: readonly {
    username: string;
    room?: string | null;
    seat?: string | null;
    machine?: string | null;
    members?: readonly string[];
    organization?: string | null;
    short_name?: string | null;
    pronunciation?: string | null;
  }[],
): {
  username: string;
  room: string | null;
  seat: string | null;
  machine: string | null;
  members: string[];
  organization: string | null;
  short_name: string | null;
  pronunciation: string | null;
}[] {
  const now = new Map(current.map((p) => [p.username.toLowerCase(), p]));
  return entries.map((entry) => {
    const had = now.get(entry.username.toLowerCase());
    return {
      username: entry.username,
      room: entry.room === undefined ? (had?.room ?? null) : entry.room,
      seat: entry.seat === undefined ? (had?.seat ?? null) : entry.seat,
      machine:
        entry.machine === undefined ? (had?.machine ?? null) : entry.machine,
      members: entry.members ?? [...(had?.members ?? [])],
      organization:
        entry.organization === undefined
          ? (had?.organization ?? null)
          : entry.organization,
      short_name:
        entry.short_name === undefined
          ? (had?.short_name ?? null)
          : entry.short_name,
      pronunciation:
        entry.pronunciation === undefined
          ? (had?.pronunciation ?? null)
          : entry.pronunciation,
    };
  });
}

/** A roster row whose display name differs from its account's. */
export interface RosterRename {
  row: number;
  user_id: number;
  username: string;
  from: string;
  to: string;
}

/**
 * The accounts in `accounts` whose display name `entries` change, in roster
 * order. A row with no display name, or with the one the account already
 * has, changes nothing. Usernames match without regard to case.
 */
export function rosterRenames(
  entries: readonly RosterEntry[],
  accounts: readonly { id: number; username: string; display_name: string }[],
): RosterRename[] {
  const byName = new Map(accounts.map((a) => [a.username.toLowerCase(), a]));
  const renames: RosterRename[] = [];
  for (const entry of entries) {
    const account = byName.get(entry.username.toLowerCase());
    if (!account || entry.display_name === undefined) continue;
    if (entry.display_name === account.display_name) continue;
    renames.push({
      row: entry.row,
      user_id: account.id,
      username: account.username,
      from: account.display_name,
      to: entry.display_name,
    });
  }
  return renames;
}
