import { API_LIMITS } from '@broccoli/web-sdk/api';
import { unguardFormula } from '@broccoli/web-sdk/utils';

import {
  isValidDisplayName,
  isValidPassword,
  isValidUsername,
} from '../../../lib/account-rules.ts';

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
  | 'users.create.csvNeedsHeader'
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
 * The most users one request of an import sends: few enough that an import
 * shows its progress, and never more than the server takes.
 */
export const IMPORT_BATCH_SIZE = Math.min(500, API_LIMITS.createUsersMax);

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

/** The longest each profile field may be. */
export const PROFILE_MAX_CHARS: Record<ProfileField, number> = {
  organization: API_LIMITS.organizationMaxChars,
  short_name: API_LIMITS.shortNameMaxChars,
  pronunciation: API_LIMITS.pronunciationMaxChars,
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

/** Other names a header may give a column, as a venue's own sheet has them. */
const COLUMN_ALIASES: Readonly<Record<string, string>> = {
  user_name: 'username',
  用户名: 'username',
  账号: 'username',
  帐号: 'username',
  队名: 'display_name',
  队伍名称: 'display_name',
  密码: 'password',
  教室: 'room',
  赛场: 'room',
  机房: 'room',
  考场: 'room',
  房间: 'room',
  座位: 'seat',
  座位号: 'seat',
  hostname: 'machine',
  主机名: 'machine',
  机器: 'machine',
  机器名: 'machine',
  队员: 'members',
  成员: 'members',
  school: 'organization',
  学校: 'organization',
  单位: 'organization',
  简称: 'short_name',
};

/**
 * Names that may mean a team's name or something else, such as its number or
 * the person who leads it: they name the display name only in a sheet where
 * nothing else does.
 */
const LOOSE_NAMES: ReadonlySet<string> = new Set([
  'team',
  'team_name',
  'name',
  '队伍',
  '名称',
  '姓名',
]);

/** A header cell as names are compared: case, width, spaces and hyphens
    aside. */
function headerName(header: string): string {
  return header
    .normalize('NFKC')
    .trim()
    .toLowerCase()
    .replace(/[\s-]+/g, '_');
}

/** The column `header` names by its own name or another word for it. */
function columnName(header: string): string {
  const name = headerName(header);
  return COLUMN_ALIASES[name] ?? name;
}

/** Whether `header` names the username column. */
export function isUsernameHeader(header: string): boolean {
  return columnName(header) === 'username';
}

/**
 * Whether `cell` reads as a header of a team sheet. `password` alone does
 * not: it is a password someone may have given an account.
 */
function isKnownHeader(cell: string): boolean {
  const name = columnName(cell);
  return (
    LOOSE_NAMES.has(name) ||
    (name !== 'password' && (TEAM_COLUMNS as readonly string[]).includes(name))
  );
}

/**
 * The column each of `headers` is, '' for one that is not read, and the
 * headers not read, as they are written. A column two headers name is read
 * from the one that has its own name, or else the first; a loose name counts
 * only when it alone can name the display name.
 */
function readHeaders(
  headers: readonly string[],
  allowed: readonly string[],
): { columns: string[]; ignoredColumns: string[] } {
  const names = headers.map(columnName);
  const loose = names.flatMap((name, index) =>
    LOOSE_NAMES.has(name) ? [index] : [],
  );
  if (loose.length === 1 && !names.includes('display_name')) {
    names[loose[0]!] = 'display_name';
  }
  const from = new Map<string, number>();
  names.forEach((name, index) => {
    if (!allowed.includes(name)) return;
    const own = headerName(headers[index]!) === name;
    const other = from.get(name);
    if (other === undefined) from.set(name, index);
    else if (own && headerName(headers[other]!) !== name) from.set(name, index);
  });
  const ignoredColumns: string[] = [];
  const columns = names.map((name, index) => {
    if (from.get(name) === index) return name;
    const header = headers[index]!.trim();
    if (header) ignoredColumns.push(header);
    return '';
  });
  return { columns, ignoredColumns };
}

/** Whether `value` is a room or a seat a contestant can have. */
function isValidSeatField(value: string): boolean {
  return (
    [...value].length <= API_LIMITS.seatFieldMaxChars && !/\p{Cc}/u.test(value)
  );
}

/** Whether `value` is a hostname a machine can have. */
function isValidMachine(value: string): boolean {
  return (
    value.length <= API_LIMITS.seatFieldMaxChars &&
    /^[A-Za-z0-9._-]+$/.test(value)
  );
}

/**
 * The names a `members` cell lists, in order: split on semicolons, the
 * Chinese comma or enumeration comma, or vertical bars, each trimmed, blanks
 * dropped. A plain comma is no separator, since a CSV field holds one only
 * quoted and an English name may carry one ("Wang, Alice").
 */
export function splitMembers(cell: string): string[] {
  return cell
    .split(/[;；，、|｜]/u)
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
  return (
    names.length <= API_LIMITS.membersMax && names.every(isValidDisplayName)
  );
}

/**
 * What separates the fields of `text`, read from its first record outside
 * quotes: a tab wherever there is one, since cells copied from a spreadsheet
 * are tab separated and keep their commas unquoted, otherwise the first
 * semicolon or comma. The first field is a username or a column's name, so it
 * holds neither.
 */
function csvSeparator(text: string): string {
  let quoted = false;
  let first = '';
  // As `csvRecords` reads it: a quote opens a quoted field only at its start.
  let fieldStart = true;
  for (let i = text.startsWith('\uFEFF') ? 1 : 0; i < text.length; i += 1) {
    const c = text[i]!;
    if (quoted) {
      if (c !== '"') continue;
      if (text[i + 1] === '"') i += 1;
      else quoted = false;
    } else if (c === '"' && fieldStart) {
      quoted = true;
      fieldStart = false;
    } else if (c === '\t') return c;
    else if (c === '\n') {
      // Blank lines before the first record are not it.
      if (first) break;
      fieldStart = true;
    } else {
      if (!first && (c === ',' || c === ';')) first = c;
      fieldStart = c === first;
    }
  }
  return first || ',';
}

/** A record of a roster and the spreadsheet row it is in. */
interface RosterRow {
  row: number;
  fields: string[];
}

/**
 * The records of RFC 4180 CSV `text`, whatever separates its fields
 * (`csvSeparator`): a quoted field may hold separators, newlines and doubled
 * quotes, lines end in LF or CRLF, a leading byte-order mark is dropped, and
 * blank lines are skipped but counted, as a spreadsheet numbers its rows. A
 * quote inside a field that does not start with one is text.
 */
function csvRecords(text: string): RosterRow[] {
  const separator = csvSeparator(text);
  const records: RosterRow[] = [];
  let row = 1;
  let record: string[] = [];
  let field = '';
  let fieldStart = true;
  let quoted = false;
  let i = text.startsWith('\uFEFF') ? 1 : 0;
  const endField = () => {
    record.push(field);
    field = '';
    fieldStart = true;
  };
  const endRecord = () => {
    endField();
    if (record.length > 1 || record[0] !== '') {
      records.push({ row, fields: record });
    }
    record = [];
    row += 1;
  };
  for (; i < text.length; i += 1) {
    const c = text[i]!;
    if (quoted) {
      if (c !== '"') field += c;
      else if (text[i + 1] === '"') {
        field += '"';
        i += 1;
      } else quoted = false;
    } else if (c === separator) endField();
    else if (c === '\n') endRecord();
    else if (c === '"' && fieldStart) {
      quoted = true;
      fieldStart = false;
    } else if (c !== '\r') {
      field += c;
      fieldStart = false;
    }
  }
  if (quoted) throw new BulkUsersError('users.create.csvUnclosedQuote');
  endRecord();
  return records;
}

/** A roster as its columns and rows, whatever it was written in. */
interface RosterTable {
  columns: readonly string[];
  rows: RosterRow[];
  /** The header's columns that are not read, as the header writes them. */
  ignoredColumns: string[];
  /** Whether no header names the columns, so they are read by position. */
  headerless: boolean;
}

/**
 * A CSV roster's columns and data records, each with its spreadsheet row
 * number. A first row with a username column is a header naming the columns
 * in any order (`readHeaders`); a column not in `allowed` is not read and is
 * named in `ignoredColumns`, so a venue's own sheet imports as it is and
 * whoever imports it sees what was left out. Without a header the columns
 * are `CSV_COLUMNS` in that order, and a sheet that does not look like them
 * is refused: read by position, its third column would become passwords. A
 * cell loses the formula guard of a sheet this app saved, except a password,
 * which is saved and read character for character.
 */
function csvRoster(
  text: string,
  allowed: readonly string[] = CSV_COLUMNS,
): RosterTable {
  const records = csvRecords(text);
  const headerless = !records[0]?.fields.some(isUsernameHeader);
  let columns: readonly string[] = CSV_COLUMNS;
  let ignoredColumns: string[] = [];
  if (!headerless) {
    ({ columns, ignoredColumns } = readHeaders(
      records.shift()!.fields,
      allowed,
    ));
  } else if (records.length > 0) {
    const top = records[0]!.fields;
    const fits =
      !top.some(isKnownHeader) &&
      isValidUsername(top[0]!.trim()) &&
      records.every(({ fields }) =>
        fields.slice(CSV_COLUMNS.length).every((cell) => cell.trim() === ''),
      );
    if (!fits) throw new BulkUsersError('users.create.csvNeedsHeader');
  }
  return {
    columns,
    rows: records.map(({ row, fields }) => ({
      row,
      fields: (headerless ? fields.slice(0, columns.length) : fields).map(
        (cell, at) =>
          columns[at] === 'password' ? cell : unguardFormula(cell),
      ),
    })),
    ignoredColumns,
    headerless,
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
  const records = input.map(
    (item: unknown): Record<string, unknown> =>
      typeof item === 'string'
        ? { username: item }
        : item && typeof item === 'object'
          ? (item as Record<string, unknown>)
          : {},
  );
  const headers = [...new Set(records.flatMap((r) => Object.keys(r)))];
  // Bare usernames, and rows that name none, are rows with a username column.
  if (!headers.some(isUsernameHeader)) headers.unshift('username');
  const { columns, ignoredColumns } = readHeaders(headers, allowed);
  return {
    columns,
    rows: records.map((record, index) => ({
      row: index + 1,
      fields: headers.map((header) => {
        const value = record[header];
        return Array.isArray(value)
          ? joinMembers(value.map(String))
          : value == null
            ? ''
            : String(value);
      }),
    })),
    ignoredColumns,
    headerless: false,
  };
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
  reason: /** It has more cells than the header has columns, so which is which
        cannot be told. */
  | 'extraCells'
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
  /** Whether no header names the columns, so a third one is passwords. */
  headerless: boolean;
}

/**
 * A roster of teams, the one file that sets a contest up: each row an
 * account by username, the name and password it takes if it is new, where
 * the team sits, its machine, its members and its profile. CSV, or JSON
 * when it starts with `[`. A row whose username, display name, password,
 * seat, machine, members or profile no account or contestant can have, or
 * that repeats an earlier row's username, or with cells past the header's
 * columns, is skipped and named rather than
 * refusing the roster. At most `IMPORT_MAX_USERS` rows.
 */
export function parseTeamRoster(text: string): EnrollmentRoster {
  const table = isJsonRoster(text)
    ? jsonRoster(text.replace(/^\uFEFF/, ''), TEAM_COLUMNS)
    : csvRoster(text, TEAM_COLUMNS);
  return readRoster(table);
}

function readRoster({
  columns,
  rows,
  ignoredColumns,
  headerless,
}: RosterTable): EnrollmentRoster {
  if (rows.length > IMPORT_MAX_USERS) {
    throw new BulkUsersError('users.create.tooMany');
  }
  if (rows.length === 0) {
    throw new BulkUsersError('admin.bulkParticipantsEmpty');
  }
  const column = columns.indexOf('username');
  const nameColumn = columns.indexOf('display_name');
  const passwordColumn = columns.indexOf('password');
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
    if (fields.slice(columns.length).some((value) => value.trim() !== '')) {
      skipped.push({ row, username, reason: 'extraCells' });
    } else if (!username || !isValidUsername(username)) {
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
  return { entries, skipped, hasSeats, ignoredColumns, headerless };
}

/** What one row of a seat plan sets: a field left out stays as it is, null
    clears it. */
export type SeatAssignment = { username: string } & Partial<
  Record<'room' | 'seat' | 'machine' | ProfileField, string | null> & {
    members: string[];
  }
>;

/**
 * The seats to send for `entries`: only the columns the roster has, so a
 * plan of only seats leaves the rest alone, whoever changed it since the
 * page was read.
 */
export function seatsToAssign(
  entries: readonly RosterEntry[],
): SeatAssignment[] {
  return entries.map(
    // The account's own columns are not seats.
    ({ row: _row, display_name: _name, password: _password, ...seat }) => seat,
  );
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
