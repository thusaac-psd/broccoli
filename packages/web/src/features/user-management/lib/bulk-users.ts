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
  | 'users.create.csvUnknownColumn'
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

    if (
      password !== undefined &&
      (new TextEncoder().encode(password).length < 8 ||
        new TextEncoder().encode(password).length > 128)
    ) {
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
 * The columns a CSV roster enrolled in a contest may name: an account's, and
 * where the contestant sits. The user import refuses the seat columns, since
 * a seat belongs to a contest, not to an account.
 */
const ENROLL_COLUMNS = [
  ...CSV_COLUMNS,
  'room',
  'seat',
  'members',
  ...PROFILE_FIELDS,
] as const;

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

/** The columns of a seat plan without a header, in order. */
const SEAT_PLAN_COLUMNS = ['username', 'room', 'seat'] as const;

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

/**
 * A CSV roster's columns and data records, each with its spreadsheet row
 * number. A first row whose first field is `username` is a header naming the
 * columns, in any order and case, from `allowed` (by default `username`,
 * `display_name` and `password`); without one the columns are `defaults` in
 * that order.
 */
function csvRoster(
  text: string,
  allowed: readonly string[] = CSV_COLUMNS,
  defaults: readonly string[] = CSV_COLUMNS,
): {
  columns: readonly string[];
  rows: { row: number; fields: string[] }[];
} {
  const records = csvRecords(text);
  let columns: readonly string[] = defaults;
  let first = 1;
  if (records[0]?.[0]?.trim().toLowerCase() === 'username') {
    columns = records.shift()!.map((name) => name.trim().toLowerCase());
    first = 2;
    if (columns.some((name) => !allowed.includes(name))) {
      throw new BulkUsersError('users.create.csvUnknownColumn');
    }
  }
  return {
    columns,
    rows: records.map((fields, index) => ({ row: first + index, fields })),
  };
}

/**
 * A CSV roster as the records `normalizeBulkUsers` reads (see `csvRoster`
 * for its columns). An empty field is left out.
 */
function csvUsers(text: string): unknown[] {
  const { columns, rows } = csvRoster(text);
  return rows.map(({ fields }) => {
    if (fields.length > columns.length) {
      throw new BulkUsersError('users.create.csvTooManyFields');
    }
    const user: Record<string, string> = {};
    fields.forEach((value, index) => {
      if (value !== '') user[columns[index]] = value;
    });
    return user;
  });
}

/**
 * A roster as typed or read from a file: JSON when it starts with `[`,
 * otherwise CSV. At most `IMPORT_MAX_USERS` users.
 */
export function parseUserList(text: string): ParsedBulkUser[] {
  const trimmed = text.replace(/^\uFEFF/, '').trimStart();
  const input: unknown = trimmed.startsWith('[')
    ? JSON.parse(trimmed)
    : csvUsers(text);
  if (Array.isArray(input) && input.length > IMPORT_MAX_USERS) {
    throw new BulkUsersError('users.create.tooMany');
  }
  return normalizeBulkUsers(input);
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
  /** Blank as null; left out (undefined) when the roster has no such column. */
  room?: string | null;
  seat?: string | null;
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
    | 'invalidMembers'
    | 'invalidProfile'
    | 'duplicate';
}

/** A CSV roster read for enrolment. */
export interface EnrollmentRoster {
  entries: RosterEntry[];
  skipped: SkippedRosterRow[];
  /** Whether the roster names a `room`, `seat`, `members` or profile column. */
  hasSeats: boolean;
}

/**
 * The usernames of a CSV roster, the one the user import reads, to enrol
 * in a contest, with the display names it gives them and the `room` and
 * `seat` columns it may add. Passwords are not read: they belong to the
 * accounts, which already exist. A row whose username no account can have,
 * whose display name no account can have, or that repeats an earlier row's,
 * is skipped and named rather than refusing the roster. At most
 * `IMPORT_MAX_USERS` rows.
 */
export function parseEnrollmentRoster(text: string): EnrollmentRoster {
  return readRoster(text, CSV_COLUMNS, true);
}

/**
 * A seat plan: the contestants of a contest, by username, and the room and
 * seat of each. Without a header its columns are `username`, `room`,
 * `seat`; with one, any roster column may come too and only these three are
 * read. Rows are skipped as `parseEnrollmentRoster` skips them.
 */
export function parseSeatPlan(text: string): EnrollmentRoster {
  return readRoster(text, SEAT_PLAN_COLUMNS, false);
}

function readRoster(
  text: string,
  defaults: readonly string[],
  readNames: boolean,
): EnrollmentRoster {
  const { columns, rows } = csvRoster(text, ENROLL_COLUMNS, defaults);
  if (rows.length > IMPORT_MAX_USERS) {
    throw new BulkUsersError('users.create.tooMany');
  }
  if (rows.length === 0) {
    throw new BulkUsersError('admin.bulkParticipantsEmpty');
  }
  const column = columns.indexOf('username');
  const nameColumn = readNames ? columns.indexOf('display_name') : -1;
  const roomColumn = columns.indexOf('room');
  const seatColumn = columns.indexOf('seat');
  const membersColumn = columns.indexOf('members');
  const profileColumns = PROFILE_FIELDS.map(
    (field) => [field, columns.indexOf(field)] as const,
  ).filter(([, index]) => index >= 0);
  const hasSeats =
    roomColumn >= 0 ||
    seatColumn >= 0 ||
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
        ...(roomColumn >= 0 && { room: cell(fields, roomColumn) }),
        ...(seatColumn >= 0 && { seat: cell(fields, seatColumn) }),
        ...(members !== null && { members }),
        ...profile,
      });
    }
  }
  return { entries, skipped, hasSeats };
}

/**
 * The seats to send for `entries`: a room, seat, members or profile field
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
    members?: readonly string[];
    organization?: string | null;
    short_name?: string | null;
    pronunciation?: string | null;
  }[],
): {
  username: string;
  room: string | null;
  seat: string | null;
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

/**
 * The roster rows of the usernames an enrolment found no account for, in
 * roster order. Usernames match without regard to case, as accounts do.
 */
export function notFoundRows(
  roster: EnrollmentRoster,
  notFound: readonly string[],
): RosterEntry[] {
  const missing = new Set(notFound.map((name) => name.toLowerCase()));
  return roster.entries.filter((entry) =>
    missing.has(entry.username.toLowerCase()),
  );
}
