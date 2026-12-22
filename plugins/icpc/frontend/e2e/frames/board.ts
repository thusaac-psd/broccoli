// A results presentation the size of a final, for the frame checker's reels:
// 200 teams, 12 problems, and the steps a server computes to turn the
// frozen board into the final one. One team, the climber, sits 150th with a
// frozen solve that takes it to third, so a reel can show the longest climb
// a final sees.
import type { ResolverResponse, ResolverStep } from '../../src/results/board';
import type { ProblemCell } from '../../src/types';

export const TEAMS = 200;
export const PROBLEMS = 12;
/** The climber's name, for the jump dialog. */
export const CLIMBER = 'Team 151 University';
/** A team near the foot whose frozen solve climbs a few places. */
export const HOPPER = 'Team 190 University';

/** A fixed scatter in [0, 1): the same board every run. */
const scatter = (n: number) => {
  const x = Math.sin(n * 12.9898 + 4.1414) * 43758.5453;
  return x - Math.floor(x);
};

interface Team {
  name: string;
  cells: (ProblemCell | null)[];
  /** The frozen results each pending cell turns into. */
  frozen: Map<number, ProblemCell>;
}

const solvedCell = (time: number, attempts: number): ProblemCell => ({
  attempts,
  solved: true,
  time,
  penalty: time + 20 * attempts,
});

const scoreOf = (cells: (ProblemCell | null)[]) => ({
  solved: cells.filter((c) => c?.solved).length,
  penalty: cells.reduce(
    (sum, c) => sum + (c?.solved ? (c.penalty ?? 0) : 0),
    0,
  ),
  solve_minutes_latest_first: cells
    .flatMap((c) => (c?.solved ? [c.time ?? 0] : []))
    .sort((a, b) => b - a),
});

function teams(): Team[] {
  const out: Team[] = [];
  for (let i = 0; i < TEAMS; i++) {
    const name = `Team ${String(i + 1).padStart(3, '0')} University`;
    // Two leaders on 8, then a wide field on 7, then the tail on fewer:
    // the climber, 7 with the worst penalty, sits at the foot of the field.
    const solved =
      i < 2 ? 8 : i <= 150 ? 7 : Math.max(1, 6 - Math.floor((i - 151) / 10));
    const cells: (ProblemCell | null)[] = new Array(PROBLEMS).fill(null);
    for (let p = 0; p < solved; p++) {
      const time = 10 + Math.floor(scatter(i * 31 + p) * 200);
      cells[p] = solvedCell(
        i === 150 ? 260 + p : time,
        i === 150 ? 3 : Math.floor(scatter(i * 7 + p) * 3),
      );
    }
    // Wrong tries on a problem it never solves.
    if (solved < PROBLEMS && scatter(i * 3) < 0.5) {
      cells[solved] = {
        attempts: 1 + Math.floor(scatter(i * 5) * 3),
        solved: false,
      };
    }
    const frozen = new Map<number, ProblemCell>();
    const pend = (p: number, result: ProblemCell) => {
      const was = cells[p];
      cells[p] = { attempts: was?.attempts ?? 0, solved: false, pending: 1 };
      frozen.set(p, {
        ...result,
        attempts: (was?.attempts ?? 0) + result.attempts,
      });
    };
    if (i === 150) {
      // The climber's frozen solve: 8 solved, behind the two leaders.
      pend(8, solvedCell(270, 0));
    } else if (i === 189) {
      pend(PROBLEMS - 1, solvedCell(250, 0));
    } else if (scatter(i * 11) < 0.3) {
      // Some frozen tries in the tail and the field fail, some solve late.
      const p = PROBLEMS - 1 - Math.floor(scatter(i * 13) * 2);
      const solves = scatter(i * 17) < 0.4 && i > 150;
      pend(p, solves ? solvedCell(285, 1) : { attempts: 1, solved: false });
    }
    out.push({ name, cells, frozen });
  }
  return out;
}

/** Lower is better: more solved, then less penalty, then the team. */
const key = (team: number, cells: (ProblemCell | null)[]) => {
  const s = scoreOf(cells);
  return [-s.solved, s.penalty, team];
};
const before = (a: number[], b: number[]) =>
  a[0] !== b[0] ? a[0]! < b[0]! : a[1] !== b[1] ? a[1]! < b[1]! : a[2]! < b[2]!;

/**
 * The board, or with `tied` Team 018 given Team 118's results, so the two
 * share fourth place on the final board: with
 * four golds and one silver, the gold line moves down a place and no team
 * wins silver, so its line leaves.
 */
export function resolver(tied = false): ResolverResponse {
  const all = teams();
  if (tied) {
    const [from, to] = [all[117]!, all[17]!];
    to.cells = from.cells.map((c) => (c ? { ...c } : null));
    to.frozen = new Map(from.frozen);
  }
  const cells = all.map((t) => [...t.cells]);
  const order = all.map((_, i) => i);
  order.sort((a, b) => (before(key(a, cells[a]!), key(b, cells[b]!)) ? -1 : 1));
  const initial = order.map((team) => ({
    team,
    score: scoreOf(cells[team]!),
    cells: [...cells[team]!],
  }));
  const steps: ResolverStep[] = [];
  const final = new Set<number>();
  // From the foot up: the lowest team not yet final shows its next frozen
  // result, or, with none left, takes its final place.
  for (;;) {
    let at = order.length - 1;
    while (at >= 0 && final.has(order[at]!)) at--;
    if (at < 0) break;
    const team = order[at]!;
    const p = cells[team]!.findIndex((c) => c?.pending);
    if (p < 0) {
      const mine = scoreOf(cells[team]!);
      const rank =
        1 +
        order.filter((other) => {
          const s = scoreOf(cells[other]!);
          return (
            s.solved > mine.solved ||
            (s.solved === mine.solved && s.penalty < mine.penalty)
          );
        }).length;
      steps.push({ kind: 'finalize', team, position: at, rank });
      final.add(team);
      continue;
    }
    const cell = all[team]!.frozen.get(p)!;
    cells[team]![p] = cell;
    order.splice(at, 1);
    const k = key(team, cells[team]!);
    let to = 0;
    while (to < order.length && before(key(order[to]!, cells[order[to]!]!), k))
      to++;
    order.splice(to, 0, team);
    steps.push({
      kind: 'reveal',
      team,
      problem: p,
      from: at,
      to,
      cell,
      score: scoreOf(cells[team]!),
    });
  }
  return {
    revealed: false,
    ceremony: null,
    judging: false,
    frozen_since_ms: Date.parse('2026-06-01T13:00:00Z'),
    penalty_minutes: 20,
    problem_labels: Array.from({ length: PROBLEMS }, (_, i) =>
      String.fromCharCode(65 + i),
    ),
    teams: all.map((t, i) => ({
      user_id: 1000 + i,
      username: `team${i + 1}`,
      display_name: t.name,
    })),
    initial,
    steps,
  };
}
