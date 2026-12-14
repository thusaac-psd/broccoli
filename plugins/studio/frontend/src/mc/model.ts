// The MC page's decisions, kept apart from React so they unit-test: what a
// shot is about, and the crib's entries by team and by problem.
import type { BoardFeed, BoardRow, Crib, Shot } from '../feed/types.ts';
import type { Moment } from '../moments/moments.ts';
import { type ProblemStats, problemStats } from '../stats.ts';

/** What a shot is about: one team, one problem, or nothing in particular. */
export type Subject =
  | { kind: 'team'; userId: number }
  | { kind: 'problem'; label: string }
  | null;

const whole = (value: unknown): number | undefined =>
  typeof value === 'number' && Number.isInteger(value) && value >= 0
    ? value
    : undefined;

/**
 * What `shot` is about, so the MC's page opens it: the team on a team card
 * or the one a board centres on, the problem of a first solve or the one
 * problem stats mark.
 */
export function subjectOf(shot: Shot | null | undefined): Subject {
  if (!shot) return null;
  const params = shot.params ?? {};
  const team = whole(params.team) ?? whole(params.around);
  if ((shot.scene === 'team' || shot.scene === 'board') && team !== undefined) {
    return { kind: 'team', userId: team };
  }
  if (
    (shot.scene === 'first-solve' || shot.scene === 'stats') &&
    typeof params.problem === 'string' &&
    params.problem
  ) {
    return { kind: 'problem', label: params.problem };
  }
  return null;
}

/** What a talking point is about, for the crib to open: its team, else its problem. */
export function subjectOfMoment(moment: Moment): Subject {
  if (moment.kind === 'first-solve' && moment.problem) {
    return { kind: 'problem', label: moment.problem };
  }
  if (moment.team) return { kind: 'team', userId: moment.team.userId };
  return null;
}

/** Whether two subjects name the same team or problem. */
export function sameSubject(a: Subject, b: Subject): boolean {
  if (a === null || b === null) return a === b;
  if (a.kind === 'team' && b.kind === 'team') return a.userId === b.userId;
  if (a.kind === 'problem' && b.kind === 'problem') return a.label === b.label;
  return false;
}

/** One problem as the MC reads it: the board's counts and the desk's notes. */
export interface ProblemCrib extends ProblemStats {
  title?: string;
  idea: string;
  note: string;
}

/**
 * The board's problems, each with its title and notes from `crib` where it
 * names them (by problem id).
 */
export function problemCribs(
  board: BoardFeed | null,
  crib: Crib | null,
): ProblemCrib[] {
  const notes = new Map(
    (crib?.problems ?? []).map((problem) => [problem.problem_id, problem]),
  );
  return (board ? problemStats(board) : []).map((line) => {
    const note = notes.get(line.id);
    return {
      ...line,
      title: note?.title,
      idea: note?.idea ?? '',
      note: note?.note ?? '',
    };
  });
}

/** How to say each team's name, by user id. */
export function pronunciations(crib: Crib | null): Map<number, string> {
  return new Map(
    (crib?.teams ?? []).map((team) => [team.user_id, team.pronunciation]),
  );
}

/** The team `userId` on the board. */
export function rowOf(
  board: BoardFeed | null,
  userId: number,
): BoardRow | undefined {
  return board?.rows.find((row) => row.user_id === userId);
}

/** How long the MC's page may go without news before it says so. */
export const STALE_MS = 5_000;

/** A read as the staleness check needs it (`Source` in the feed). */
interface Read {
  okAt: number | null;
  failed: number | null;
  dirtySince: number | null;
}

/**
 * How long, in milliseconds at `now`, the page has shown `reads` (the show
 * and the board) without news it should have had, or `null` while it is
 * current. While the live stream is up, an unchanged read is current and
 * only a heard change still unread ages it; while the stream is down, or a
 * read fails, every read is as old as its last answer. Only an age of
 * `STALE_MS` or more counts, so one slow read raises nothing. `since` is
 * when the page opened, for a read never answered.
 */
export function notUpdatingFor(
  reads: Read[],
  live: boolean,
  now: number,
  since: number,
): number | null {
  const failing = reads.some((read) => read.failed !== null);
  const ages = reads.map((read) =>
    live && !failing
      ? read.dirtySince === null
        ? 0
        : now - read.dirtySince
      : now - (read.okAt ?? since),
  );
  const age = Math.max(0, ...ages);
  return age >= STALE_MS ? age : null;
}
