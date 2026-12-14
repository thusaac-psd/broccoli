import type { Shot } from './feed/types.ts';

/** The scenes this screen draws. */
export const SCENES = [
  'blank',
  'board',
  'team',
  'stats',
  'first-solve',
  'paused',
  'lower-third',
  'hold',
  'ceremony',
] as const;
export type Scene = (typeof SCENES)[number];

/** A shot with its params read and checked: what a scene draws from. */
export interface SceneShot {
  scene: Scene;
  /** The bar's notice, on any scene that has the bar. */
  notice?: string;
  /** board: the 0-based page of rows. */
  page?: number;
  /** board: the user the rows centre on, highlighted. */
  around?: number;
  /** team: the team's user id. */
  team?: number;
  /** first-solve: the problem's label; stats: the problem it marks. */
  problem?: string;
  /** paused: why, and what happens next. */
  reason?: string;
  note?: string;
  /** lower-third: who is speaking. */
  name?: string;
  role?: string;
  /** hold: what the frame says. */
  text?: string;
}

const text = (value: unknown, max = 200): string | undefined =>
  typeof value === 'string' && value.trim()
    ? value.trim().slice(0, max)
    : undefined;
const whole = (value: unknown): number | undefined =>
  typeof value === 'number' && Number.isInteger(value) && value >= 0
    ? value
    : undefined;

/**
 * The shot to draw for `program`: a scene this screen does not know (one a
 * newer console takes) keeps `last`, so the frame never blanks by surprise;
 * no show yet draws nothing. A param of the wrong type is left out.
 */
export function resolveShot(
  program: Shot | undefined,
  last: SceneShot,
): SceneShot {
  if (!program) return last;
  if (!(SCENES as readonly string[]).includes(program.scene)) return last;
  const p = program.params ?? {};
  return {
    scene: program.scene as Scene,
    notice: text(p.notice),
    page: whole(p.page),
    around: whole(p.around),
    team: whole(p.team),
    problem: text(p.problem, 8),
    reason: text(p.reason),
    note: text(p.note),
    name: text(p.name, 80),
    role: text(p.role, 80),
    text: text(p.text),
  };
}
