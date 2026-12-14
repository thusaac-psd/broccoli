// The split scene: up to eight teams side by side, each slot playing the
// team's screen (its webcam while the board holds results). Which teams,
// where each slot sits, and how a rotating split steps through the board.

import type { BoardFeed } from './feed/types.ts';

/** The most teams a split shows. */
export const SPLIT_MAX = 8;
/** How long a rotating split shows each group of teams. */
export const ROTATE_EVERY_MS = 20_000;

/** A slot of the 1920×1080 frame, in px. Exported so a venue that plays a
    slot through an OBS media source can place the source on it. */
export interface Slot {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Four slots, two by two, as the design spec places them. */
const FOUR: Slot[] = [
  { x: 170, y: 48, w: 782, h: 440 },
  { x: 968, y: 48, w: 782, h: 440 },
  { x: 170, y: 504, w: 782, h: 440 },
  { x: 968, y: 504, w: 782, h: 440 },
];

/** Eight slots, four by two, centred above the bar. */
const EIGHT: Slot[] = Array.from({ length: 8 }, (_, i) => ({
  x: 68 + (i % 4) * 448,
  y: 200 + Math.floor(i / 4) * 272,
  w: 440,
  h: 248,
}));

/** The slots for `count` teams: four for up to four, eight beyond. */
export function splitSlots(count: number): Slot[] {
  return count > 4 ? EIGHT : FOUR;
}

/** A shot's `teams` param as the split reads it: user ids, each once, at
    most `SPLIT_MAX`. */
export function readTeams(value: unknown): number[] {
  if (!Array.isArray(value)) return [];
  const out: number[] = [];
  for (const id of value) {
    if (typeof id === 'number' && Number.isInteger(id) && id > 0) {
      if (!out.includes(id)) out.push(id);
    }
    if (out.length === SPLIT_MAX) break;
  }
  return out;
}

/** The board's place order of `teams`, any team off the board last. */
function byPlace(board: BoardFeed | null, teams: number[]): number[] {
  const at = new Map((board?.rows ?? []).map((row, i) => [row.user_id, i]));
  return [...teams].sort(
    (a, b) => (at.get(a) ?? Infinity) - (at.get(b) ?? Infinity),
  );
}

/** `teams` with `team` added in place order, or taken out if it is there;
    a full split takes no more. */
export function toggleTeam(
  board: BoardFeed | null,
  teams: unknown,
  team: number,
): number[] {
  const now = readTeams(teams);
  if (now.includes(team)) return now.filter((id) => id !== team);
  if (now.length >= SPLIT_MAX) return now;
  return byPlace(board, [...now, team]);
}

/** The board's top `size` teams. */
export function topTeams(board: BoardFeed | null, size: number): number[] {
  return (board?.rows ?? []).slice(0, size).map((row) => row.user_id);
}

/** `size` teams around `team` by place, `team` among them. */
export function aroundTeams(
  board: BoardFeed | null,
  team: number,
  size: number,
): number[] {
  const rows = board?.rows ?? [];
  const at = rows.findIndex((row) => row.user_id === team);
  if (at < 0) return [];
  const start = Math.max(
    0,
    Math.min(at - Math.floor((size - 1) / 2), rows.length - size),
  );
  return rows.slice(start, start + size).map((row) => row.user_id);
}

/** The group of `size` a rotating split shows at `nowMs`, stepping down the
    board every `ROTATE_EVERY_MS` and wrapping. Read from the server clock
    alone, so every output shows the same group at the same moment. */
export function rotation(
  board: BoardFeed | null,
  size: number,
  nowMs: number,
): number[] {
  const rows = board?.rows ?? [];
  if (rows.length === 0) return [];
  const groups = Math.ceil(rows.length / size);
  const group = Math.floor(nowMs / ROTATE_EVERY_MS) % groups;
  return rows
    .slice(group * size, group * size + size)
    .map((row) => row.user_id);
}
