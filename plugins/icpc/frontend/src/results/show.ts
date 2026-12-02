// What the presenter and the audience screen share: where the show stands,
// the keys that move it, and the messages between the presenter's window and
// the audience's. Both windows render the same board from the same state, so
// the audience screen needs nothing but what the presenter sends.

import type { Beat, Medals, ResolverResponse } from './board.ts';

export const SPEEDS = [0.5, 1, 2, 4] as const;
export type Speed = (typeof SPEEDS)[number];

export interface ShowState {
  /** The beat shown: -1 is the frozen board, past the end the final one. */
  beat: number;
  /** Opened at a beat, nothing is highlighted until the first press. */
  resting: boolean;
  /** A press animates; a jump lands at once. */
  animate: boolean;
  blackout: boolean;
  speed: Speed;
}

export type Command =
  | 'next'
  | 'back'
  | 'play'
  | 'faster'
  | 'slower'
  | 'blackout'
  | 'jump'
  | 'fullscreen'
  | 'hud'
  | 'help';

/**
 * The command a key gives. Presentation clickers send PageDown and PageUp
 * (or the arrows), and "b" or "." to black the screen.
 */
export function commandOf(key: string): Command | null {
  switch (key) {
    case 'ArrowRight':
    case 'PageDown':
    case ' ':
    case 'Enter':
      return 'next';
    case 'ArrowLeft':
    case 'PageUp':
    case 'Backspace':
      return 'back';
    case 'p':
    case 'P':
      return 'play';
    case '+':
    case '=':
      return 'faster';
    case '-':
    case '_':
      return 'slower';
    case 'b':
    case 'B':
    case '.':
      return 'blackout';
    case 'j':
    case 'J':
    case '/':
      return 'jump';
    case 'f':
    case 'F':
      return 'fullscreen';
    case 'h':
    case 'H':
      return 'hud';
    case '?':
      return 'help';
    default:
      return null;
  }
}

export interface ShowSetup {
  data: ResolverResponse;
  beats: Beat[];
  medals: Medals;
  title: string;
}

/**
 * What a presenter tells the audience screens. `from` names the presenter,
 * and `started` when its window opened: a screen follows the newest one, so
 * a second presenter tab takes over instead of fighting the first.
 */
export type ToAudience =
  | {
      type: 'setup';
      from: string;
      started: number;
      setup: ShowSetup;
      state: ShowState;
    }
  | { type: 'state'; from: string; state: ShowState }
  | { type: 'bye'; from: string };

/**
 * What an audience screen tells the presenters. `from` names the screen; a
 * command goes `to` the one presenter the screen follows.
 */
export type ToPresenter =
  | { type: 'hello'; from: string; width: number; height: number }
  | { type: 'size'; from: string; width: number; height: number }
  | { type: 'command'; from: string; to: string; command: Command }
  | { type: 'bye'; from: string };

/**
 * The channel between a contest's presenter and its audience screen. It
 * stays inside this browser: both windows are the organizer's own.
 */
export function showChannel(contestId: number): BroadcastChannel | null {
  if (typeof BroadcastChannel === 'undefined') return null;
  return new BroadcastChannel(`icpc-results-presentation:${contestId}`);
}

/** The audience screen's address: the presentation page in audience mode. */
export const AUDIENCE_PARAM = 'screen';
export const AUDIENCE_VALUE = 'audience';

/** The commands the audience screen passes on: a clicker aimed at it. */
export const AUDIENCE_COMMANDS: readonly Command[] = [
  'next',
  'back',
  'play',
  'faster',
  'slower',
  'blackout',
];
