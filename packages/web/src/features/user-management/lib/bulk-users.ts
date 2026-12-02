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
    if ([...name].length > 64 || /\p{Cc}/u.test(name)) {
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

/** The columns a CSV roster may name in its header. */
const CSV_COLUMNS = ['username', 'display_name', 'password'] as const;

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
 * columns, in any order and case, from `username`, `display_name` and
 * `password`; without one the columns are those three in that order.
 */
function csvRoster(text: string): {
  columns: readonly string[];
  rows: { row: number; fields: string[] }[];
} {
  const records = csvRecords(text);
  let columns: readonly string[] = CSV_COLUMNS;
  let first = 1;
  if (records[0]?.[0]?.trim().toLowerCase() === 'username') {
    columns = records.shift()!.map((name) => name.trim().toLowerCase());
    first = 2;
    if (
      columns.some((name) => !(CSV_COLUMNS as readonly string[]).includes(name))
    ) {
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

/** A roster row to enrol: its spreadsheet row number and username. */
export interface RosterEntry {
  row: number;
  username: string;
}

/** A roster row left out of an enrolment, and why. */
export interface SkippedRosterRow extends RosterEntry {
  reason: 'invalid' | 'duplicate';
}

/** A CSV roster read for enrolment. */
export interface EnrollmentRoster {
  entries: RosterEntry[];
  skipped: SkippedRosterRow[];
}

/**
 * The usernames of a CSV roster, the one the user import reads, to enrol
 * in a contest. Only the `username` column is read: display names and
 * passwords belong to the accounts, which already exist. A row whose
 * username no account can have, or that repeats an earlier row's, is
 * skipped and named rather than refusing the roster. At most
 * `IMPORT_MAX_USERS` rows.
 */
export function parseEnrollmentRoster(text: string): EnrollmentRoster {
  const { columns, rows } = csvRoster(text);
  if (rows.length > IMPORT_MAX_USERS) {
    throw new BulkUsersError('users.create.tooMany');
  }
  if (rows.length === 0) {
    throw new BulkUsersError('admin.bulkParticipantsEmpty');
  }
  const column = columns.indexOf('username');
  const entries: RosterEntry[] = [];
  const skipped: SkippedRosterRow[] = [];
  const seen = new Set<string>();
  for (const { row, fields } of rows) {
    const username = (fields[column] ?? '').trim();
    const key = username.toLowerCase();
    if (!username || !isValidUsername(username)) {
      skipped.push({ row, username, reason: 'invalid' });
    } else if (seen.has(key)) {
      skipped.push({ row, username, reason: 'duplicate' });
    } else {
      seen.add(key);
      entries.push({ row, username });
    }
  }
  return { entries, skipped };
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
