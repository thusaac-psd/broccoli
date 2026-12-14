// The results presentation as data: the frozen board, the steps the server
// computed to turn it into the final one, and the presenter's beats over
// them. Pure, so the ceremony's order and its undo are tested without a
// browser. Ranking is the server's: this module only moves rows where the
// steps say and shows equal scores as a shared rank.

import type { ProblemCell } from '../types.ts';

export interface ResolverTeam {
  user_id: number;
  username: string;
  display_name: string;
}

/** How a team stands; compared only for equality, to show ties. */
export type Score = { solved: number; penalty: number } & Record<
  string,
  unknown
>;

export interface InitialRow {
  /** Index into `teams`. */
  team: number;
  score: Score;
  /** One per problem, `null` for a problem never tried. */
  cells: (ProblemCell | null)[];
}

export type ResolverStep =
  | {
      kind: 'reveal';
      team: number;
      problem: number;
      from: number;
      to: number;
      cell: ProblemCell | null;
      score: Score;
    }
  | { kind: 'finalize'; team: number; position: number; rank: number };

export interface ResolverResponse {
  /** Whether contestants already see the final board. */
  revealed: boolean;
  /** Whether a result may still change (judging or rejudging). */
  judging: boolean;
  /**
   * The freeze window's key, not an instant to show: its scheduled start,
   * unmoved by pauses or start offsets. It keys the ceremony's fingerprint.
   */
  frozen_since_ms: number;
  penalty_minutes: number;
  problem_labels: string[];
  teams: ResolverTeam[];
  initial: InitialRow[];
  steps: ResolverStep[];
  /** The ceremony on air, while one runs: the board and steps above are
      the ones it started with. */
  ceremony?: CeremonyStatus | null;
}

/** Where the ceremony on air stands, as the server last took it. */
export interface CeremonyStatus {
  presenter: string;
  seq: number;
  spot: WireSpot;
  medals: Medals;
  /** The board as it stands now differs from the one on air: a rejudge
      since the start. */
  board_changed: boolean;
}

/** A spot as the server names it: a step's beat, not a beat's index. */
export type WireSpot =
  | { at: 'start' }
  | { at: 'end' }
  | { at: 'beat'; step: number; beat: Beat['kind'] };

/** The board at some point of the ceremony. Mutated in place by `seek`. */
export interface Board {
  /** Team at each position, best first. */
  order: number[];
  /** Position of each team. */
  position: number[];
  score: Score[];
  scoreKey: string[];
  cells: (ProblemCell | null)[][];
  /** Final rank of a finalized team, else `null`. */
  finalRank: (number | null)[];
  /** How many steps are applied. */
  applied: number;
  /** What each applied step replaced, to undo it. */
  undo: { cell: ProblemCell | null; score: Score }[];
}

const keyOf = (score: Score) => JSON.stringify(score);

export function createBoard(data: ResolverResponse): Board {
  const n = data.teams.length;
  const board: Board = {
    order: data.initial.map((row) => row.team),
    position: new Array<number>(n).fill(0),
    score: new Array<Score>(n),
    scoreKey: new Array<string>(n),
    cells: new Array<(ProblemCell | null)[]>(n),
    finalRank: new Array<number | null>(n).fill(null),
    applied: 0,
    undo: [],
  };
  data.initial.forEach((row, position) => {
    board.position[row.team] = position;
    board.score[row.team] = row.score;
    board.scoreKey[row.team] = keyOf(row.score);
    board.cells[row.team] = [...row.cells];
  });
  return board;
}

function move(board: Board, team: number, from: number, to: number) {
  if (from === to) return;
  board.order.splice(from, 1);
  board.order.splice(to, 0, team);
  const [lo, hi] = from < to ? [from, to] : [to, from];
  for (let p = lo; p <= hi; p++) board.position[board.order[p]] = p;
}

function apply(board: Board, step: ResolverStep) {
  if (step.kind === 'finalize') {
    board.finalRank[step.team] = step.rank;
    board.undo.push({ cell: null, score: board.score[step.team] });
  } else {
    board.undo.push({
      cell: board.cells[step.team][step.problem],
      score: board.score[step.team],
    });
    board.cells[step.team][step.problem] = step.cell;
    board.score[step.team] = step.score;
    board.scoreKey[step.team] = keyOf(step.score);
    move(board, step.team, step.from, step.to);
  }
  board.applied++;
}

function revert(board: Board, step: ResolverStep) {
  const undo = board.undo.pop()!;
  if (step.kind === 'finalize') {
    board.finalRank[step.team] = null;
  } else {
    move(board, step.team, step.to, step.from);
    board.cells[step.team][step.problem] = undo.cell;
    board.score[step.team] = undo.score;
    board.scoreKey[step.team] = keyOf(undo.score);
  }
  board.applied--;
}

/** Applies or undoes steps until exactly `applied` of them are applied. */
export function seek(board: Board, steps: ResolverStep[], applied: number) {
  const target = Math.max(0, Math.min(applied, steps.length));
  while (board.applied < target) apply(board, steps[board.applied]);
  while (board.applied > target) revert(board, steps[board.applied - 1]);
}

/**
 * The rank each position shows: a finalized team its final rank, and equal
 * scores otherwise the higher one of the pair.
 */
export function displayRanks(board: Board): number[] {
  const ranks = new Array<number>(board.order.length);
  for (let p = 0; p < board.order.length; p++) {
    const team = board.order[p];
    const final = board.finalRank[team];
    const same =
      p > 0 && board.scoreKey[team] === board.scoreKey[board.order[p - 1]];
    ranks[p] = final ?? (same ? ranks[p - 1] : p + 1);
  }
  return ranks;
}

export type Medal = 'gold' | 'silver' | 'bronze';

export const MEDALS: readonly Medal[] = ['gold', 'silver', 'bronze'];

export interface Medals {
  gold: number;
  silver: number;
  bronze: number;
}

/**
 * The medal a final rank earns: the first `gold` ranks gold, and so on. A
 * team that solved nothing earns none.
 */
export function medalFor(
  rank: number,
  solved: number,
  medals: Medals,
): Medal | null {
  if (solved === 0) return null;
  if (rank <= medals.gold) return 'gold';
  if (rank <= medals.gold + medals.silver) return 'silver';
  if (rank <= medals.gold + medals.silver + medals.bronze) return 'bronze';
  return null;
}

/**
 * A presenter's press: open a pending cell (`arm`), show its result
 * (`resolve`), settle a team's place (`finalize`), or honour it (`award`).
 */
export interface Beat {
  kind: 'arm' | 'resolve' | 'finalize' | 'award';
  step: number;
}

export interface PresentationOptions {
  medals: Medals;
  /** Pause on every team that solved a problem first. */
  honourFirstSolves: boolean;
}

/** What each team ends the ceremony with, for the awards. */
export interface Tally {
  /** Problems each team solved first. */
  firstSolves: number[];
  /** Problems each team solved. */
  solved: number[];
}

/** Whether the finalized team earns a pause of its own. */
export function earnsAward(
  step: Extract<ResolverStep, { kind: 'finalize' }>,
  tally: Tally,
  options: PresentationOptions,
): boolean {
  const solved = tally.solved[step.team];
  return (
    (step.rank === 1 && solved > 0) ||
    medalFor(step.rank, solved, options.medals) !== null ||
    (options.honourFirstSolves && tally.firstSolves[step.team] > 0)
  );
}

/**
 * The presenter's beats over `steps`. A team is finalized only once its
 * cells are final, so `tally` (`finalTally`) holds for it.
 */
export function buildBeats(
  steps: ResolverStep[],
  tally: Tally,
  options: PresentationOptions,
): Beat[] {
  const beats: Beat[] = [];
  steps.forEach((step, i) => {
    if (step.kind === 'reveal') {
      beats.push({ kind: 'arm', step: i }, { kind: 'resolve', step: i });
    } else {
      beats.push({ kind: 'finalize', step: i });
      if (earnsAward(step, tally, options)) {
        beats.push({ kind: 'award', step: i });
      }
    }
  });
  return beats;
}

/**
 * What each team ends with on the final board, from the steps: a cell is
 * set either on the frozen board or by a reveal.
 */
export function finalTally(data: ResolverResponse): Tally {
  const cells = data.teams.map(() => [] as (ProblemCell | null)[]);
  for (const row of data.initial) cells[row.team] = [...row.cells];
  for (const step of data.steps) {
    if (step.kind === 'reveal') cells[step.team][step.problem] = step.cell;
  }
  return {
    firstSolves: cells.map(
      (row) => row.filter((c) => c?.solved && c.first_solve).length,
    ),
    solved: cells.map((row) => row.filter((c) => c?.solved).length),
  };
}

/**
 * A point of the ceremony that outlives its beats: the step and what the
 * beat did with it. Beats come and go with the options (an award pause),
 * steps do not.
 */
export type Spot =
  | { at: 'start' }
  | { at: 'end' }
  | { at: 'beat'; step: number; kind: Beat['kind'] };

export function spotOf(beats: Beat[], index: number): Spot {
  if (index < 0) return { at: 'start' };
  if (index >= beats.length) return { at: 'end' };
  return { at: 'beat', step: beats[index].step, kind: beats[index].kind };
}

/**
 * The beat to rest on to resume at `spot`: never past what was shown. An
 * armed cell rests before its arm, so the next press opens it again, and a
 * beat the options no longer have rests on the last beat before it.
 */
export function restingBeat(beats: Beat[], spot: Spot): number {
  if (spot.at === 'start') return -1;
  if (spot.at === 'end') return beats.length;
  const exact = beats.findIndex(
    (b) => b.step === spot.step && b.kind === spot.kind,
  );
  if (exact >= 0) return spot.kind === 'arm' ? exact - 1 : exact;
  let last = -1;
  beats.forEach((b, i) => {
    if (b.step <= spot.step) last = i;
  });
  return last;
}

/**
 * Tells ceremonies apart: a rejudge that keeps the number of steps but
 * changes them is another ceremony.
 */
export function boardFingerprint(data: ResolverResponse): string {
  const text = JSON.stringify([data.frozen_since_ms, data.initial, data.steps]);
  // FNV-1a, 32 bits: a checksum, not a secret.
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return `${data.teams.length}:${data.steps.length}:${(hash >>> 0).toString(16)}`;
}

/** Steps applied while beat `index` shows (-1: none; past the end: all). */
export function appliedAt(beats: Beat[], index: number, total: number) {
  if (index < 0) return 0;
  if (index >= beats.length) return total;
  const beat = beats[index];
  return beat.kind === 'arm' ? beat.step : beat.step + 1;
}

/** The board position the cursor is at when step `i` runs. */
export function cursorOf(step: ResolverStep): number {
  return step.kind === 'reveal' ? step.from : step.position;
}

/**
 * The first beat whose cursor is above `position` (0-based): where a
 * presentation starts that reveals everything below it at once. The
 * cursor only climbs, so every later beat is above it too.
 */
export function beatAbove(
  beats: Beat[],
  steps: ResolverStep[],
  position: number,
): number {
  const index = beats.findIndex(
    (beat) => cursorOf(steps[beat.step]) < position,
  );
  return index < 0 ? beats.length : index;
}

/** The first beat about `team`. */
export function beatOfTeam(
  beats: Beat[],
  steps: ResolverStep[],
  team: number,
): number {
  const index = beats.findIndex((beat) => steps[beat.step].team === team);
  return index < 0 ? beats.length : index;
}

/** How many cells are still pending on the frozen board. */
export function pendingCells(data: ResolverResponse): {
  cells: number;
  teams: number;
} {
  let cells = 0;
  let teams = 0;
  for (const row of data.initial) {
    const pending = row.cells.filter((c) => (c?.pending ?? 0) > 0).length;
    cells += pending;
    if (pending > 0) teams++;
  }
  return { cells, teams };
}

export interface Standing {
  team: number;
  rank: number;
  /** Position on the frozen board, to show how far a team climbed. */
  frozenPosition: number;
  score: Score;
}

/** The final standings the ceremony ends on, best first. */
export function finalStandings(data: ResolverResponse): Standing[] {
  const board = createBoard(data);
  const frozen = [...board.position];
  seek(board, data.steps, data.steps.length);
  const ranks = displayRanks(board);
  return board.order.map((team, position) => ({
    team,
    rank: board.finalRank[team] ?? ranks[position],
    frozenPosition: frozen[team],
    score: board.score[team],
  }));
}

export interface MedalLine {
  tier: Medal;
  /** How many places lie above the line. */
  places: number;
}

/**
 * Where each medal line stands on `board` as the reveal goes, so a line
 * tells the audience nothing the board has not shown yet. A line moves to
 * its final place (`final`, from {@link medalLines}) only once the last team
 * above it is finalized, so its medal is shown; until then it stands at its
 * configured count of places, drawn no lower than the finalized teams. A
 * tier nobody wins disappears once every team below the tier above is
 * finalized without it.
 */
export function shownMedalLines(
  final: MedalLine[],
  medals: Medals,
  board: Board,
): MedalLine[] {
  const n = board.order.length;
  // The teams settled from the bottom: everything at or below `open` is
  // finalized, so a line there gives nothing away.
  let open = n;
  while (open > 0 && board.finalRank[board.order[open - 1]] != null) open--;
  const lines: MedalLine[] = [];
  let configured = 0;
  let settledAbove = 0;
  for (const tier of MEDALS) {
    configured += medals[tier];
    const line = final.find((l) => l.tier === tier);
    if (line) {
      if (line.places > open) {
        settledAbove = line.places;
        lines.push(line);
        continue;
      }
      // This line has not settled, so no tier below can be known to vanish.
      settledAbove = Infinity;
    } else if (settledAbove <= n && settledAbove >= open) {
      continue;
    }
    if (medals[tier] === 0) continue;
    const places = Math.min(configured, open);
    if (lines[lines.length - 1]?.places === places) continue;
    lines.push({ tier, places });
  }
  return lines;
}

/**
 * Where each medal line falls on the final board: under the last team that
 * ends with that medal or a better one. Ties share a medal and teams that
 * solved nothing earn none, so a line follows the medals, not the counts.
 */
export function medalLines(
  data: ResolverResponse,
  medals: Medals,
): MedalLine[] {
  const solved = finalTally(data).solved;
  const won = MEDALS.map(() => 0);
  for (const step of data.steps) {
    if (step.kind !== 'finalize') continue;
    const medal = medalFor(step.rank, solved[step.team], medals);
    if (medal) won[MEDALS.indexOf(medal)]++;
  }
  const lines: MedalLine[] = [];
  let places = 0;
  MEDALS.forEach((tier, i) => {
    if (won[i] === 0) return;
    places += won[i];
    lines.push({ tier, places });
  });
  return lines;
}
