import { PLUGIN_OUTAGE_POLL_MS } from '../hooks/poll.ts';
import { livePace } from '../live/pace.ts';
import type { PluginOutage } from '../submission/types.ts';
import type { ContestPhase } from './types.ts';

// When to ask the server about a contest again. The server decides the
// phase on its own clock; these only decide when to ask.

/** What the pace of a contest's queries reads of it (`ContestResponse`). */
export interface ContestPaceInputs {
  phase: ContestPhase;
  start_time: string;
  timeline: {
    ends_at: string;
    paused_since?: string | null;
    closes_at?: string;
  };
  plugin_outage?: PluginOutage | null;
}

/**
 * The instant the contest's phase next changes for a contestant, while it is
 * upcoming or running: when to ask the server for its phase again. A paused
 * contest's end moves with the pause, so none is due until it resumes; the
 * paused poll notices the resume.
 */
export function nextPhaseChange(contest: ContestPaceInputs): number | null {
  if (contest.phase === 'upcoming') return Date.parse(contest.start_time);
  if (contest.phase === 'running' && !contest.timeline.paused_since) {
    // It runs until its latest contestant is done.
    return Date.parse(contest.timeline.closes_at ?? contest.timeline.ends_at);
  }
  return null;
}

/**
 * How often a contest whose phase change is due is asked for it, until the
 * server reports the new phase (its clock may be a moment behind ours).
 */
export const PHASE_DUE_POLL_MS = 1_000;

/**
 * Seats spread their first ask after a phase change over this long, so a
 * contest hall does not ask at the same server instant.
 */
export const PHASE_DUE_SPREAD_MS = 3_000;

/** The longest wait a browser timer holds (longer ones fire at once). */
const MAX_TIMER_MS = 2 ** 31 - 1;

/**
 * How often a running contest with nothing due is asked for, so an outage
 * that starts or ends while its page is open shows within about a minute.
 * Its budget: one request per open seat per minute, so a hall of 1,000
 * seats asks about 17 times a second, spread across the minute.
 */
export const RUNNING_CONTEST_POLL_MS = 60_000;

/**
 * How often a board that may still change (a scoreboard while its contest
 * runs or its judging is pending) is asked for again. Its budget: one request
 * per open seat every half minute, spread across it by each seat's pace.
 */
export const LIVE_BOARD_POLL_MS = 30_000;

/**
 * How often a paused contest is asked for, so a resume reopens every seat
 * within about ten seconds. Its budget: one request per open seat every ten
 * seconds, only while the contest is paused, so a hall of 5,000 seats asks
 * about 500 times a second for one contest row.
 */
export const PAUSED_CONTEST_POLL_MS = 10_000;

/** When this seat asks about a contest, drawn once per page load. */
export interface SeatPace {
  /** Its place in the spread of asks after a phase change. */
  phaseOffsetMs: number;
  /**
   * Its pace for a running contest: within a quarter of
   * `RUNNING_CONTEST_POLL_MS` either way, so seats that opened the page
   * together drift apart instead of asking in lockstep.
   */
  runningPollMs: number;
  /**
   * Its pace for a live board: within a quarter of `LIVE_BOARD_POLL_MS`
   * either way, for the same reason.
   */
  liveBoardPollMs: number;
  /**
   * Its pace for a paused contest: within a quarter of
   * `PAUSED_CONTEST_POLL_MS` either way, for the same reason.
   */
  pausedPollMs: number;
}

/** A seat's pace, drawn with `random`. */
export function seatPace(random: () => number): SeatPace {
  return {
    phaseOffsetMs: Math.round(random() * PHASE_DUE_SPREAD_MS),
    runningPollMs: Math.round(RUNNING_CONTEST_POLL_MS * (0.75 + random() / 2)),
    liveBoardPollMs: Math.round(LIVE_BOARD_POLL_MS * (0.75 + random() / 2)),
    pausedPollMs: Math.round(PAUSED_CONTEST_POLL_MS * (0.75 + random() / 2)),
  };
}

/** This seat's pace. */
export const SEAT_PACE: SeatPace = seatPace(Math.random);

/**
 * The pace of any query that follows a contest's phase or outage, as its
 * `refetchInterval` through `pollInterval`: the contest itself, or a
 * plugin's view of it such as a scoreboard. It is the wait until the phase is
 * due to change, plus the seat's `phaseOffsetMs`; once due,
 * `PHASE_DUE_POLL_MS`; while the contest runs, at most the seat's
 * `runningPollMs`, and while it is paused its `pausedPollMs` (`LIVE_POLL_FACTOR`
 * times as seldom while the page hears of the contest's changes live,
 * `heard`: a resume is then heard at once); while its plugin is out, at most `PLUGIN_OUTAGE_POLL_MS`;
 * otherwise `false`. `nowMs` is the server's clock (`serverNow()`). Before
 * the change the answer moves with the clock but always names the same
 * instant, and otherwise it stays put, so a timer restarted on every render
 * still fires.
 */
export function contestPollPace(
  contest: ContestPaceInputs,
  nowMs: number,
  seat: SeatPace = SEAT_PACE,
  heard = false,
): number | false {
  const due = nextPhaseChange(contest);
  const untilDue =
    due === null
      ? Infinity
      : Math.max(due + seat.phaseOffsetMs - nowMs, 0) || PHASE_DUE_POLL_MS;
  const pace = Math.min(
    untilDue,
    contest.phase === 'running' ? seat.runningPollMs : Infinity,
    contest.phase === 'running' && contest.timeline.paused_since
      ? livePace(heard, seat.pausedPollMs)
      : Infinity,
    contest.plugin_outage ? PLUGIN_OUTAGE_POLL_MS : Infinity,
  );
  return pace === Infinity ? false : Math.min(pace, MAX_TIMER_MS);
}

/**
 * How long after its end a contest may still be extended while pages show it:
 * within it, a page that hears nothing live keeps asking.
 */
export const EXTENSION_WINDOW_MS = 60 * 60_000;

/**
 * The pace of the contest itself, which every view of it reads its phase
 * from: `contestPollPace`, and while the page does not hear of the contest's
 * changes live (`heard`), at most the seat's `runningPollMs` before the start,
 * which an organizer may bring forward, and for `EXTENSION_WINDOW_MS` after
 * the end, which one may extend.
 */
export function contestInfoPace(
  contest: ContestPaceInputs,
  nowMs: number,
  seat: SeatPace = SEAT_PACE,
  heard = false,
): number | false {
  const pace = contestPollPace(contest, nowMs, seat, heard);
  if (heard) return pace;
  const { ends_at, closes_at } = contest.timeline;
  const mayMove =
    contest.phase === 'upcoming' ||
    (contest.phase === 'ended' &&
      nowMs < Date.parse(closes_at ?? ends_at) + EXTENSION_WINDOW_MS);
  if (!mayMove) return pace;
  return Math.min(pace === false ? Infinity : pace, seat.runningPollMs);
}

/**
 * The pace of a contest plugin's board: while the board may still change
 * (`live`, as the plugin answers it), at most the seat's `liveBoardPollMs`;
 * and always when the contest's phase or outage turns over
 * (`contestPollPace`). `contest` is absent until the contest loads. A board
 * that hears of its changes live (`heard`, from `useLiveTopic`) asks only
 * `LIVE_POLL_FACTOR` times as seldom while it may change, to catch what an
 * event missed.
 */
export function liveBoardPace(
  contest: Parameters<typeof contestPollPace>[0] | null | undefined,
  live: boolean,
  nowMs: number,
  seat: SeatPace = SEAT_PACE,
  heard = false,
): number | false {
  const pace = contest ? contestPollPace(contest, nowMs, seat) : false;
  if (!live) return pace;
  return Math.min(
    livePace(heard, seat.liveBoardPollMs),
    pace === false ? Infinity : pace,
  );
}
