// The MC page's decisions, kept apart from React so they unit-test: what a
// shot is about, and the crib's entries by team and by problem.
import type {
  BoardFeed,
  BoardRow,
  CeremonyFeed,
  Crib,
  Shot,
} from '../feed/types.ts';
import { hidesResults } from '../standing.ts';
import { type ProblemStats, problemStats } from '../stats.ts';
import { reasonTeam, type Suggestion } from '../suggestions/suggestions.ts';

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
 * or a replay or the one a board centres on, the problem of a first solve or the one
 * problem stats mark.
 */
export function subjectOf(shot: Shot | null | undefined): Subject {
  if (!shot) return null;
  const params = shot.params ?? {};
  const team = whole(params.team) ?? whole(params.around);
  if (
    (shot.scene === 'team' ||
      shot.scene === 'board' ||
      shot.scene === 'replay') &&
    team !== undefined
  ) {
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

/**
 * What `shot` is about, the ceremony's included: on the ceremony, the team
 * the presenter is on, so the MC's page opens how to say its name.
 */
export function subjectOnAir(
  shot: Shot | null | undefined,
  ceremony: CeremonyFeed | null,
): Subject {
  if (shot?.scene === 'ceremony') {
    const focus = ceremony?.started ? ceremony.focus : undefined;
    return focus ? { kind: 'team', userId: focus.user_id } : null;
  }
  return subjectOf(shot);
}

/** What a suggestion is about, for the crib to open: the problem of a
    first solve, else its team. */
export function subjectOfSuggestion(suggestion: Suggestion): Subject {
  const { reason } = suggestion;
  if (reason.key === 'first-solve') {
    return { kind: 'problem', label: reason.problem };
  }
  const team = reasonTeam(reason);
  return team === null ? null : { kind: 'team', userId: team };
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
  /** The board says who solved what, so the counts mean something. */
  counted: boolean;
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
  const counted = board !== null && !hidesResults(board);
  return (board ? problemStats(board) : []).map((line) => {
    const note = notes.get(line.id);
    return {
      ...line,
      counted,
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
