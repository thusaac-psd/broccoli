// Auto-cut on the console that drives it: which moment to cut to now, or
// whether to go back, by the same rules the server checks at the move
// (`show.rs`), so the console never asks for a cut the server refuses.
// Kept apart from React so it unit-tests.
import type { Capture, RelayStatus, Show, Why } from '../feed/types.ts';
import type { Moment } from '../moments/moments.ts';
import { sameShot } from './model.ts';

/** The quiet auto-cut keeps after any move made by hand. */
export const MANUAL_QUIET_MS = 20_000;
/** The least a shot stays on air before auto-cut moves on. */
export const MIN_SHOT_MS = 15_000;
/** How long auto-cut leaves a team before cutting to it again. */
export const REPEAT_MS = 60_000;
/** The longest auto-cut keeps its own shot before going back. */
export const DWELL_MS = 40_000;
/** How old a moment may be, since this console first saw it, for a cut. */
export const FRESH_MS = 20_000;
/** How often the driving console tells the server it is there. */
export const BEAT_MS = 5_000;
/** The scenes auto-cut may cut away from, besides its own shot. */
export const AUTO_FROM: readonly string[] = ['board', 'team'];

/** A moment as auto-cut's reason, in the words the moment list uses. */
export function whyOf(moment: Moment): Why {
  const why: Why = { kind: moment.kind };
  if (moment.team) {
    why.team = moment.team.userId;
    why.name = moment.team.name;
  }
  if (moment.problem !== undefined) why.problem = moment.problem;
  if (moment.passes !== undefined) why.passes = moment.passes;
  if (moment.tries !== undefined) why.tries = moment.tries;
  if (moment.minutes !== undefined) why.minutes = moment.minutes;
  return why;
}

/** What the driving console does now. */
export type AutoStep =
  | { kind: 'cut'; moment: Moment; why: Why }
  | { kind: 'return' }
  | null;

/**
 * The step auto-cut takes at `nowMs` on `show`, driven by `console`: the
 * best moment that is fresh, about a team it may show and not shown in the
 * last minute; else back to where it cut away from once its shot has run
 * `DWELL_MS`; else nothing.
 */
export function autoStep({
  show,
  console,
  nowMs,
  moments,
  firstSeen,
  showable,
  answered = 0,
}: {
  show: Show | null;
  console: string;
  nowMs: number;
  /** Best first. */
  moments: readonly Moment[];
  /** When this console first saw each moment, by id. */
  firstSeen: ReadonlyMap<string, number>;
  /** Whether a team's feed may go on air now. */
  showable: (team: number) => boolean;
  /**
   * The version of the show this console's last auto move answered. A step
   * decided on an older show (a render the answer had not reached yet)
   * would make that move again, so it waits for the answer.
   */
  answered?: number;
}): AutoStep {
  const auto = show?.auto;
  if (!show || !auto || auto.driver?.console !== console) return null;
  if (show.version < answered) return null;
  if (auto.paused || show.held) return null;
  const since = (at: number | null | undefined) =>
    at == null ? Infinity : nowMs - at;
  if (since(show.manual_at_ms) < MANUAL_QUIET_MS) return null;
  const onAir = since(show.on_air_at_ms);
  if (onAir < MIN_SHOT_MS) return null;
  const own = auto.own !== null && sameShot(auto.own, show.program);
  if (!own && !AUTO_FROM.includes(show.program.scene)) return null;
  const recent = new Set(
    auto.recent
      .filter((cut) => nowMs - cut.at_ms < REPEAT_MS)
      .map((cut) => cut.team),
  );
  for (const moment of moments) {
    const seen = firstSeen.get(moment.id);
    if (seen === undefined || nowMs - seen > FRESH_MS) continue;
    if (sameShot(moment.shot, show.program)) continue;
    const team = moment.team?.userId;
    if (team !== undefined && (recent.has(team) || !showable(team))) continue;
    return { kind: 'cut', moment, why: whyOf(moment) };
  }
  if (own && auto.returns_to && onAir >= DWELL_MS) return { kind: 'return' };
  return null;
}

/**
 * Whether team `team`'s feed may go on air: with no relay a team shot
 * draws the team's card alone; otherwise the feed the shot plays (its
 * screen, or its webcam while screens may not go on air) is up, and its
 * machine is neither paused, stopped nor waiting for staff to confirm it.
 * Until the relay's word is read, no team is.
 */
export function teamShowable({
  relayUrl,
  relay,
  capture,
  team,
  screens,
}: {
  relayUrl: string | null;
  relay: RelayStatus | null;
  capture: Capture | null;
  team: number;
  screens: boolean;
}): boolean {
  if (relayUrl === null) return true;
  const feeds = relay?.teams.find((each) => each.user_id === team);
  if (!feeds) return false;
  if ((screens ? feeds.screen : feeds.cam).state !== 'up') return false;
  if (capture?.paused) return false;
  const machine = capture?.agents.find((agent) => agent.user_id === team);
  return !machine || (!machine.stopped && !machine.reenrolled);
}

/** How long the console shows auto-cut's last cut or return, and why it
    stopped. */
export const NOTE_SHOWN_MS = 60_000;
export const OFF_SHOWN_MS = 120_000;
