import type { Shot } from './feed/types.ts';
import { readTeams } from './split.ts';

/** The scenes this screen draws. */
export const SCENES = [
  'blank',
  'board',
  'team',
  'split',
  'stats',
  'first-solve',
  'paused',
  'lower-third',
  'hold',
  'ceremony',
  'slate',
  'replay',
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
  /** team, replay: the team's user id. */
  team?: number;
  /** replay: when the verdict it replays was given, epoch milliseconds on
      the server's clock (the server stamps it). */
  verdictAt?: number;
  /** team: the big slot plays the webcam rather than the screen. split:
      each slot plays the webcam, or (`both`) the screen with the webcam
      in its corner. */
  view?: 'cam' | 'both';
  /** split: the teams, in slot order. */
  teams?: number[];
  /** split: steps down the board in groups of this many instead. */
  rotate?: 4 | 8;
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
  /** slate: the slate's id, and the version taken (the server stamps it). */
  slate?: number;
  version?: number;
  /** A viewer's danmaku over any scene: who sent it, and what. */
  chat?: { name: string; text: string };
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
    verdictAt: program.scene === 'replay' ? whole(p.verdict_at_ms) : undefined,
    view:
      p.view === 'cam'
        ? 'cam'
        : p.view === 'both' && program.scene === 'split'
          ? 'both'
          : undefined,
    teams: program.scene === 'split' ? readTeams(p.teams) : undefined,
    rotate: p.rotate === 4 || p.rotate === 8 ? p.rotate : undefined,
    problem: text(p.problem, 8),
    reason: text(p.reason),
    note: text(p.note),
    name: text(p.name, 80),
    role: text(p.role, 80),
    text: text(p.text),
    slate: whole(p.slate),
    version: whole(p.version),
    chat: readChat(p.chat),
  };
}

/** A shot's danmaku, when it has one with text. */
function readChat(value: unknown): SceneShot['chat'] {
  if (typeof value !== 'object' || value === null) return undefined;
  const chat = value as Record<string, unknown>;
  const said = text(chat.text, 80);
  return said ? { name: text(chat.name, 40) ?? '', text: said } : undefined;
}

/**
 * What a cut in OBS follows: `shot` without what changes over or within it
 * while it stays on air. A danmaku comes and goes by itself, Auto turns the
 * standings' page, and a slate updated on air is the same slate.
 */
export function cutOf(shot: Shot): Shot {
  const params = { ...withoutChat(shot).params };
  if (shot.scene === 'board') delete params.page;
  if (shot.scene === 'slate') delete params.version;
  return { ...shot, params };
}

/** `shot` without a danmaku. */
export function withoutChat(shot: Shot): Shot {
  if (!('chat' in shot.params)) return shot;
  const { chat: _chat, ...params } = shot.params;
  return { ...shot, params };
}
