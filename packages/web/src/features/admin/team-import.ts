/**
 * What importing a roster of teams into a contest does, worked out before
 * anything is sent: which rows create an account, which enrol one that
 * exists, whose names change, and where everyone sits afterwards.
 */
import {
  type EnrollmentRoster,
  IMPORT_BATCH_SIZE,
  type RosterEntry,
  type RosterRename,
  rosterRenames,
  seatsToAssign,
} from '../user-management/lib/bulk-users.ts';
import type { SeatedTeam } from './seat-plan.ts';

/** An account as the plan needs it. */
export interface KnownAccount {
  id: number;
  username: string;
  display_name: string;
}

/** A contestant already in the contest, as the plan needs them. */
export interface KnownParticipant extends SeatedTeam {
  is_deleted?: boolean;
  pronunciation?: string | null;
}

/**
 * What the import does with a row: creates its account and enrols it,
 * enrols the account it names, or finds it enrolled already.
 */
export type TeamAction = 'create' | 'enroll' | 'enrolled';

export interface TeamRow {
  entry: RosterEntry;
  action: TeamAction;
  /** The name the team shows under once imported. */
  display_name: string;
  /** The name the account has now, when the roster changes it. */
  renamedFrom?: string;
  /** Where the team sits now, when enrolled, and after the import. */
  before: { room: string | null; seat: string | null } | null;
  after: { room: string | null; seat: string | null };
}

export interface TeamImportPlan {
  roster: EnrollmentRoster;
  rows: TeamRow[];
  counts: Record<TeamAction, number>;
  renames: RosterRename[];
  /** Rows that give a password to an account that exists: it keeps its own. */
  passwordsIgnored: RosterEntry[];
  /** How many new accounts get a generated password. */
  passwordsGenerated: number;
  /** How many enrolled teams the roster moves to another room or seat. */
  moved: number;
  /** Everyone in the contest once the roster is in, to draw and check. */
  seating: SeatedTeam[];
}

const key = (username: string) => username.toLowerCase();

/** What importing `roster` does, given the accounts it names that exist and
    the contest's participants. */
export function planTeamImport(
  roster: EnrollmentRoster,
  accounts: readonly KnownAccount[],
  participants: readonly KnownParticipant[],
): TeamImportPlan {
  const account = new Map(accounts.map((a) => [key(a.username), a]));
  const enrolled = new Map(
    participants.filter((p) => !p.is_deleted).map((p) => [key(p.username), p]),
  );
  const renames = rosterRenames(roster.entries, accounts);
  const renamed = new Map(renames.map((r) => [key(r.username), r]));
  const seats = new Map(
    seatsToAssign(roster.entries, participants).map((s) => [
      key(s.username),
      s,
    ]),
  );
  const counts: Record<TeamAction, number> = {
    create: 0,
    enroll: 0,
    enrolled: 0,
  };
  const passwordsIgnored: RosterEntry[] = [];
  let passwordsGenerated = 0;
  let moved = 0;
  const after = new Map<string, SeatedTeam>(enrolled);
  const rows = roster.entries.map((entry): TeamRow => {
    const k = key(entry.username);
    const now = enrolled.get(k);
    // A contestant has an account, whatever the lookup of accounts found.
    const has = account.get(k) ?? now;
    const action: TeamAction = !has ? 'create' : now ? 'enrolled' : 'enroll';
    counts[action] += 1;
    if (has && entry.password !== undefined) passwordsIgnored.push(entry);
    if (!has && entry.password === undefined) passwordsGenerated += 1;
    const seat = seats.get(k)!;
    const display_name =
      entry.display_name ?? has?.display_name ?? entry.username;
    const before = now
      ? { room: now.room ?? null, seat: now.seat ?? null }
      : null;
    if (before && (before.room !== seat.room || before.seat !== seat.seat)) {
      moved += 1;
    }
    after.set(k, {
      username: has?.username ?? entry.username,
      display_name,
      short_name: seat.short_name,
      organization: seat.organization,
      room: seat.room,
      seat: seat.seat,
      machine: seat.machine,
      members: seat.members,
    });
    return {
      entry,
      action,
      display_name,
      renamedFrom: renamed.get(k)?.from,
      before,
      after: { room: seat.room, seat: seat.seat },
    };
  });
  return {
    roster,
    rows,
    counts,
    renames,
    passwordsIgnored,
    passwordsGenerated,
    moved,
    seating: [...after.values()],
  };
}

/** One request of an import: accounts to enrol and accounts to create. */
export interface TeamImportRequest {
  usernames: string[];
  create_users: {
    username: string;
    display_name?: string;
    password?: string;
  }[];
}

/**
 * The requests that create and enrol what `plan` names, in order: the
 * accounts that exist go with the first, and new accounts go
 * `IMPORT_BATCH_SIZE` to a request, under the server's limit. None when
 * every row is enrolled already.
 */
export function teamImportRequests(plan: TeamImportPlan): TeamImportRequest[] {
  const usernames = plan.rows
    .filter((row) => row.action === 'enroll')
    .map((row) => row.entry.username);
  const create = plan.rows
    .filter((row) => row.action === 'create')
    .map(({ entry }) => ({
      username: entry.username,
      ...(entry.display_name !== undefined && {
        display_name: entry.display_name,
      }),
      ...(entry.password !== undefined && { password: entry.password }),
    }));
  const requests: TeamImportRequest[] = [];
  for (let at = 0; at < create.length; at += IMPORT_BATCH_SIZE) {
    requests.push({
      usernames: at === 0 ? usernames : [],
      create_users: create.slice(at, at + IMPORT_BATCH_SIZE),
    });
  }
  if (requests.length === 0 && usernames.length > 0) {
    requests.push({ usernames, create_users: [] });
  }
  return requests;
}

/** A created account's sign-in with where its team sits, a row of the file
    handed to whoever puts credentials on desks. */
export interface TeamCredential {
  username: string;
  display_name: string;
  password: string;
  room: string | null;
  seat: string | null;
}

/** The sign-ins of the accounts an import created, in roster order. */
export function teamCredentials(
  plan: TeamImportPlan,
  created: readonly {
    username: string;
    display_name: string;
    password: string;
  }[],
): TeamCredential[] {
  const made = new Map(created.map((c) => [key(c.username), c]));
  return plan.rows.flatMap((row) => {
    const account = made.get(key(row.entry.username));
    return account ? [{ ...account, ...row.after }] : [];
  });
}
