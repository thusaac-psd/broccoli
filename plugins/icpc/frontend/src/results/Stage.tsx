import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Faces,
  FLIGHT_EASING,
  flightMs,
  plan,
  Swap,
  useKept,
} from '@broccoli/web-sdk/motion';
import { cn } from '@broccoli/web-sdk/utils';
import {
  type CSSProperties,
  memo,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';

import type { ProblemCell } from '../types';
import {
  appliedAt,
  type Beat,
  beatOfTeam,
  type Board,
  createBoard,
  cursorOf,
  displayRanks,
  type Medal,
  medalFor,
  type MedalLine,
  medalLines,
  type Medals,
  type ResolverResponse,
  seek,
  shownMedalLines,
} from './board';
import {
  type Command,
  commandOf,
  type ShowState,
  type Speed,
  SPEEDS,
} from './show';

/**
 * The ICPC resolver's pauses, in ms at 1x: the cursor settles on a team,
 * then on its pending cell, then holds the result (a climb, a solve that
 * stays, a miss) and lets go of the cell.
 */
export const DELAY_MS = {
  selectTeam: 1300,
  selectProblem: 1000,
  solvedMove: 2250,
  solvedStay: 1500,
  failed: 850,
  deselect: 250,
} as const;

/** Whether a beat is the first of its team's: the cursor arrives there. */
export function selectsTeam(
  beats: Beat[],
  steps: ResolverResponse['steps'],
  beat: number,
): boolean {
  const prev = beats[beat - 1];
  return !prev || steps[prev.step].team !== steps[beats[beat].step].team;
}

/**
 * How long auto-play holds a beat before the next, in ms: the resolver's
 * pauses for the steps the beat stands for. Null on an award, which waits
 * for the presenter.
 */
/**
 * How long a solved cell shows its result before its team starts to climb:
 * the flip and its burst play out on a still row, so the audience reads the
 * result before the board moves.
 */
export const LAND_MS = 650;

export function holdMs(
  beats: Beat[],
  steps: ResolverResponse['steps'],
  beat: number,
  speed: number,
): number | null {
  const { kind } = beats[beat];
  const step = steps[beats[beat].step];
  const selects = selectsTeam(beats, steps, beat) ? DELAY_MS.selectTeam : 0;
  let ms: number;
  if (kind === 'award') return null;
  if (kind === 'arm') ms = selects + DELAY_MS.selectProblem;
  else if (kind === 'resolve' && step.kind === 'reveal') {
    const climb = step.from - step.to;
    if (step.cell?.solved && climb > 0) {
      // The climb as the board plays it: it flies only the places on
      // screen, and never faster than half a row a frame, so at speed its
      // time shrinks less than the pauses around it.
      return Math.max(
        (DELAY_MS.solvedMove + DELAY_MS.deselect) / speed,
        (LAND_MS + 300 + DELAY_MS.deselect) / speed +
          moveDuration(Math.min(climb, SHOWN_ROWS), speed),
      );
    }
    ms =
      (!step.cell?.solved ? DELAY_MS.failed : DELAY_MS.solvedStay) +
      DELAY_MS.deselect;
  } else {
    // A team with nothing pending is still visited, as the resolver does.
    ms = selects
      ? selects + DELAY_MS.selectProblem + DELAY_MS.deselect
      : DELAY_MS.deselect;
  }
  return ms / speed;
}

/**
 * How long a move across `rows` rows takes at `speed`: the pace every
 * moving board keeps, longer the further, and never so fast that a frame
 * carries the board or a row more than half a row, so nothing on the board
 * ever jumps, however far it goes or however fast the show runs.
 */
export function moveDuration(rows: number, speed: number): number {
  return flightMs(Math.max(1, Math.abs(rows)), speed);
}

/** About this many rows fill the screen, whatever its resolution. */
const SHOWN_ROWS = 13;

/** One easing for every move, slow off and slow in, the one the moves are
    timed by. */
const EASE = FLIGHT_EASING;

/** How far ahead of the camera's window rows are kept in the page. */
const OVERSCAN = 4;
/** The smallest an award card's team name shrinks to before it wraps. */
const MIN_NAME_SCALE = 0.6;

export const MEDAL_STYLE: Record<
  Medal,
  {
    /** The medal's face, lit from the top left. */
    face: string;
    /** Its milled rim, catching the light around the edge. */
    rim: string;
    /** The engraved number's colour. */
    ink: string;
    edge: string;
    line: string;
    tag: string;
    text: string;
    /** The row's wash once its medal is won, as the ICPC resolver tints. */
    tint: string;
  }
> = {
  gold: {
    face: 'radial-gradient(circle at 34% 28%, #FFF8DC 0%, #F7D366 30%, #D9A52C 62%, #9C6D12 100%)',
    rim: 'conic-gradient(from 210deg, #FFF3C4, #B8860B, #FFE08A, #8A6212, #FFF3C4, #A87A16, #FFF3C4)',
    ink: '#4A3205',
    edge: 'border-l-[#E5B83B]',
    line: 'bg-[#E5B83B]/70',
    tag: 'bg-[#E5B83B]',
    text: 'text-[#F2C94C]',
    tint: 'bg-[#E5B83B]/[0.09]',
  },
  silver: {
    face: 'radial-gradient(circle at 34% 28%, #FFFFFF 0%, #E1E6EC 30%, #A9B3BF 62%, #6B7682 100%)',
    rim: 'conic-gradient(from 210deg, #FFFFFF, #8D97A3, #EEF1F5, #66707C, #FFFFFF, #7F8995, #FFFFFF)',
    ink: '#2E3640',
    edge: 'border-l-[#C3CAD3]',
    line: 'bg-[#C3CAD3]/60',
    tag: 'bg-[#C3CAD3]',
    text: 'text-[#D5DBE3]',
    tint: 'bg-[#C3CAD3]/[0.07]',
  },
  bronze: {
    face: 'radial-gradient(circle at 34% 28%, #FFE6CF 0%, #E9AC74 30%, #B5713A 62%, #7A4520 100%)',
    rim: 'conic-gradient(from 210deg, #FFE0C2, #8A4F22, #F2B88A, #6B3A16, #FFE0C2, #9A5A2A, #FFE0C2)',
    ink: '#3D210B',
    edge: 'border-l-[#CD8A4E]',
    line: 'bg-[#CD8A4E]/70',
    tag: 'bg-[#CD8A4E]',
    text: 'text-[#E3A270]',
    tint: 'bg-[#CD8A4E]/[0.09]',
  },
};

/**
 * A medal as a struck disc: a milled rim around a domed face, the number
 * engraved in it. Sized by the element's font size.
 */
export function medalDisc(medal: Medal): CSSProperties {
  const { face, rim, ink } = MEDAL_STYLE[medal];
  return {
    background: `${face} padding-box, ${rim} border-box`,
    border: '0.1em solid transparent',
    color: ink,
    textShadow: '0 0.05em 0 rgba(255, 255, 255, 0.55)',
    boxShadow:
      'inset 0 0 0 0.035em rgba(0, 0, 0, 0.22), inset 0 0.07em 0.08em rgba(255, 255, 255, 0.55), 0 0.08em 0.25em rgba(0, 0, 0, 0.5)',
  };
}

/** Each medal's colour as a plain value, for borders and type. */
const MEDAL_ACCENT: Record<Medal, string> = {
  gold: '#E5B83B',
  silver: '#C3CAD3',
  bronze: '#CD8A4E',
};

/** A beat the show is moved to from outside the presses. */
export interface Seek {
  beat: number;
  id: number;
}

export interface ShowControls {
  state: ShowState;
  playing: boolean;
  total: number;
  finished: boolean;
  /** The beat shown, unless the board rests before the first press. */
  current: Beat | null;
  next: () => void;
  back: () => void;
  go: (beat: number, animated: boolean, resting?: boolean) => void;
  setPlaying: (playing: boolean | ((on: boolean) => boolean)) => void;
  setSpeed: (speed: Speed) => void;
  /** Runs a command that moves the show; false for one it leaves alone. */
  run: (command: Command) => boolean;
}

/**
 * Where the show stands and the presses that move it. Auto-play holds each
 * beat, then presses on; it waits on an award, which the presenter
 * announces, and stops at the end. `hold` pauses it (a dialog is open).
 */
export function useShow({
  data,
  beats,
  initialBeat,
  onBeat,
  hold,
  seek,
}: {
  data: ResolverResponse;
  beats: Beat[];
  initialBeat: number;
  onBeat: (beat: number) => void;
  hold: boolean;
  /** A beat to rest at, asked for from outside the presses: each new `id`
      moves the show there once. */
  seek?: Seek | null;
}): ShowControls {
  const [state, setState] = useState<ShowState>({
    beat: initialBeat,
    resting: true,
    animate: false,
    blackout: false,
    speed: 1,
  });
  const [playing, setPlaying] = useState(false);
  const total = beats.length;
  const { beat, resting, blackout, speed } = state;
  const finished = beat >= total;
  const current = !resting && beat >= 0 && beat < total ? beats[beat] : null;

  const go = useCallback(
    (target: number, animated: boolean, rest = false) =>
      setState((s) => ({
        ...s,
        beat: Math.max(-1, Math.min(total, target)),
        resting: rest,
        animate: animated,
      })),
    [total],
  );
  // Both read the latest state, so presses that land in one frame all count.
  const next = useCallback(
    () =>
      setState((s) =>
        s.blackout
          ? { ...s, blackout: false }
          : {
              ...s,
              beat: Math.min(total, s.beat + 1),
              resting: false,
              animate: true,
            },
      ),
    [total],
  );
  const back = useCallback(() => {
    setPlaying(false);
    // Resting, back shows the beat the board rests on.
    setState((s) => ({
      ...s,
      beat: Math.max(-1, s.resting ? s.beat : s.beat - 1),
      resting: false,
      animate: false,
    }));
  }, []);
  const setSpeed = useCallback(
    (value: Speed) => setState((s) => ({ ...s, speed: value })),
    [],
  );
  const run = useCallback(
    (command: Command) => {
      switch (command) {
        case 'next':
          next();
          return true;
        case 'back':
          back();
          return true;
        case 'play':
          setPlaying((on) => !on);
          return true;
        case 'faster':
          setState((s) => ({
            ...s,
            speed:
              SPEEDS[Math.min(SPEEDS.length - 1, SPEEDS.indexOf(s.speed) + 1)],
          }));
          return true;
        case 'slower':
          setState((s) => ({
            ...s,
            speed: SPEEDS[Math.max(0, SPEEDS.indexOf(s.speed) - 1)],
          }));
          return true;
        case 'blackout':
          setState((s) => ({ ...s, blackout: !s.blackout }));
          return true;
        case 'jump':
        case 'fullscreen':
        case 'hud':
        case 'help':
          return false;
        default:
          return command satisfies never;
      }
    },
    [next, back],
  );

  useEffect(() => onBeat(beat), [beat, onBeat]);
  useEffect(() => {
    if (seek) go(seek.beat, false, true);
  }, [seek, go]);

  useEffect(() => {
    if (!playing || hold || blackout) return;
    if (finished) {
      setPlaying(false);
      return;
    }
    // Resting before the first press, the next press comes at once.
    const wait =
      beat < 0 || state.resting ? 0 : holdMs(beats, data.steps, beat, speed);
    if (wait === null) return;
    const id = setTimeout(() => go(beat + 1, true), wait);
    return () => clearTimeout(id);
  }, [
    playing,
    hold,
    blackout,
    finished,
    speed,
    beat,
    go,
    beats,
    data,
    state.resting,
  ]);

  return {
    state,
    playing,
    total,
    finished,
    current,
    next,
    back,
    go,
    setPlaying,
    setSpeed,
    run,
  };
}

/** Calls `onKey` with each key's command while `enabled`. */
export function useCommandKeys(
  onKey: (command: Command | null, event: KeyboardEvent) => void,
  enabled: boolean,
) {
  useEffect(() => {
    if (!enabled) return;
    // Enter and Space press a focused control instead (below), so a control
    // left focused (the setup's "Present" button under the stage, the jump
    // dialog's trigger) would swallow a clicker's Space: start with none.
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
    const listener = (event: KeyboardEvent) => {
      if (event.altKey || event.ctrlKey || event.metaKey) return;
      // Enter and Space on a focused control press that control.
      if (
        (event.key === 'Enter' || event.key === ' ') &&
        event.target instanceof Element &&
        event.target.closest(
          'button, a, input, select, textarea, [role="button"]',
        )
      ) {
        return;
      }
      const command = commandOf(event.key);
      if (command === 'next' || command === 'back' || command === 'jump') {
        event.preventDefault();
      }
      onKey(command, event);
    };
    window.addEventListener('keydown', listener);
    return () => window.removeEventListener('keydown', listener);
  }, [onKey, enabled]);
}

/** Whether the pointer has rested for `ms`. */
export function useIdle(ms: number): boolean {
  const [idle, setIdle] = useState(false);
  useEffect(() => {
    let id: ReturnType<typeof setTimeout> | undefined;
    const wake = () => {
      setIdle(false);
      clearTimeout(id);
      id = setTimeout(() => setIdle(true), ms);
    };
    wake();
    window.addEventListener('pointermove', wake);
    window.addEventListener('pointerdown', wake);
    return () => {
      clearTimeout(id);
      window.removeEventListener('pointermove', wake);
      window.removeEventListener('pointerdown', wake);
    };
  }, [ms]);
  return idle;
}

/** Leaving the page leaves full screen too. */
export function useLeaveFullscreenOnExit() {
  useEffect(
    () => () => {
      if (document.fullscreenElement) void document.exitFullscreen();
    },
    [],
  );
}

export function toggleFullscreen() {
  // Full screen is a nicety: a browser that refuses still presents in the
  // window.
  if (document.fullscreenElement) void document.exitFullscreen();
  else void document.documentElement.requestFullscreen?.().catch(() => {});
}

export interface StageViewProps {
  data: ResolverResponse;
  beats: Beat[];
  medals: Medals;
  title: string;
  state: ShowState;
  /** Overlays above the board: controls, dialogs. */
  children?: ReactNode;
}

const REDUCED_MOTION = '(prefers-reduced-motion: reduce)';

/** Whether the viewer asks for less motion: the board then cuts, not glides. */
function useReducedMotion(): boolean {
  return useSyncExternalStore(
    (onChange) => {
      const query = window.matchMedia(REDUCED_MOTION);
      query.addEventListener('change', onChange);
      return () => query.removeEventListener('change', onChange);
    },
    () => window.matchMedia(REDUCED_MOTION).matches,
    () => false,
  );
}

/**
 * What the audience sees: the board at the show's state, the latest result
 * in words, and the award card. It sizes everything by its own box, so the
 * same view fills a projector or a preview on the presenter's screen. It
 * renders only the rows in view, so a board of thousands of teams moves as
 * smoothly as one of ten, and it never shows a result before the press that
 * reveals it.
 */
export function StageView({
  data,
  beats,
  medals,
  title,
  state,
  children,
}: StageViewProps) {
  const { t } = useTranslation();
  const boardRef = useRef<{ data: ResolverResponse; board: Board } | null>(
    null,
  );
  if (boardRef.current?.data !== data) {
    boardRef.current = { data, board: createBoard(data) };
  }
  const board = boardRef.current.board;
  const { beat, resting, speed } = state;
  const reduced = useReducedMotion();
  const animate = state.animate && !reduced;
  const total = beats.length;

  // The board follows the beat; seeking to where it already is is free.
  seek(board, data.steps, appliedAt(beats, beat, data.steps.length));
  const ranks = displayRanks(board);
  const finalLines = useMemo(() => medalLines(data, medals), [data, medals]);
  // Drawn where the board so far puts them, never at a place the reveal has
  // yet to show.
  const lines = shownMedalLines(finalLines, medals, board);

  const current = !resting && beat >= 0 && beat < total ? beats[beat] : null;
  const step = current ? data.steps[current.step] : null;
  const finished = beat >= total;

  // The camera follows the cursor: the team of the beat shown, the place a
  // climbing team left, or, resting, where the next press happens.
  const upcoming = beat + 1 < total ? data.steps[beats[beat + 1].step] : null;
  const position = finished
    ? 0
    : step
      ? current?.kind === 'resolve' && step.kind === 'reveal'
        ? step.from
        : board.position[step.team]
      : upcoming
        ? cursorOf(upcoming)
        : 0;

  const climbed =
    current?.kind === 'resolve' &&
    step?.kind === 'reveal' &&
    step.to < step.from
      ? {
          name: data.teams[step.team].display_name,
          label: data.problem_labels[step.problem],
          rank: ranks[step.to],
          places: step.from - step.to,
        }
      : null;

  // Arriving at a team, the cursor settles on it before its pending cell
  // lights up, as the resolver selects the team and then the problem.
  const arriving =
    animate && current?.kind === 'arm' && selectsTeam(beats, data.steps, beat);
  const [armedBeat, setArmedBeat] = useState(arriving ? -2 : beat);
  if (!arriving && armedBeat !== beat) setArmedBeat(beat);
  useEffect(() => {
    if (!arriving) return;
    const id = setTimeout(
      () => setArmedBeat(beat),
      DELAY_MS.selectTeam / speed,
    );
    return () => clearTimeout(id);
  }, [arriving, beat, speed]);

  // The award shown, and the one fading out for a moment after it, so the
  // board comes back gently rather than in one bright cut.
  const award =
    current?.kind === 'award' && step?.kind === 'finalize'
      ? { beat, team: step.team, rank: step.rank }
      : null;
  const [lastAward, setLastAward] = useState(award);
  if (award && lastAward?.beat !== award.beat) setLastAward(award);
  const fading = !award && lastAward !== null;
  useEffect(() => {
    if (!fading) return;
    // The card goes when its fade ends; this only backs that up, for a fade
    // that never runs (reduced motion) or never reports its end.
    const id = setTimeout(() => setLastAward(null), animate ? 700 : 0);
    return () => clearTimeout(id);
  }, [fading, animate]);
  const card = award ?? (animate ? lastAward : null);

  const progress =
    total === 0 ? 1 : Math.max(0, Math.min(1, (beat + 1) / total));

  // Every board the show lands on without a press is a cut.
  const [cut, setCut] = useState({ beat, n: 0 });
  if (cut.beat !== beat) setCut({ beat, n: animate ? cut.n : cut.n + 1 });

  return (
    <div
      className="icpc-stage relative h-full w-full overflow-hidden bg-[#0b0d12] text-white select-none"
      style={{ containerType: 'size' }}
    >
      <div className="icpc-aurora pointer-events-none absolute inset-[-25%]" />
      {/* Behind the board, so the final standings stay clear to read. */}
      {finished && animate && <Confetti key="final" pieces={260} burst={160} />}
      <div className="absolute inset-0 flex flex-col">
        <header className="flex items-end justify-between gap-6 px-[3cqw] pt-[2.2cqh] pb-[1.4cqh]">
          <div className="min-w-0">
            <p className="text-[clamp(9px,1.1cqw,16px)] font-semibold text-sky-300/80">
              {finished
                ? t('icpc.results.stage.final')
                : t('icpc.results.stage.kicker')}
            </p>
            <h1 className="truncate text-[clamp(14px,2.6cqw,44px)] font-bold leading-tight">
              {title}
            </h1>
          </div>
          <div className="flex shrink-0 items-center gap-4 pb-1 text-[clamp(9px,1cqw,15px)] text-white/60">
            <Legend finished={finished} />
          </div>
        </header>

        {/* A press plays on the board; a jump or a step back cuts to the
            board it lands on, the old one dissolving into the new. */}
        <div className="grid min-h-0 flex-1">
          <Faces id={String(cut.n)} className="icpc-cut" as="div">
            <BoardView
              data={data}
              board={board}
              ranks={ranks}
              medals={medals}
              cursor={finished ? null : position}
              lines={lines}
              settling={
                animate &&
                current?.kind === 'finalize' &&
                step?.kind === 'finalize'
                  ? step.team
                  : null
              }
              armed={
                current?.kind === 'arm' &&
                step?.kind === 'reveal' &&
                armedBeat === beat
                  ? { team: step.team, problem: step.problem }
                  : null
              }
              resolved={
                current?.kind === 'resolve' && step?.kind === 'reveal'
                  ? { team: step.team, problem: step.problem, beat }
                  : null
              }
              movingTeam={
                animate &&
                current?.kind === 'resolve' &&
                step?.kind === 'reveal'
                  ? step.team
                  : null
              }
              cameraAt={position}
              climb={
                animate &&
                current?.kind === 'resolve' &&
                step?.kind === 'reveal' &&
                step.to < step.from
                  ? { from: step.from, to: step.to }
                  : null
              }
              animate={animate}
              speed={speed}
              caption={
                climbed && (
                  <span key={beat}>
                    {t('icpc.results.stage.solvedClimbs', {
                      team: climbed.name,
                      label: climbed.label,
                      rank: climbed.rank,
                      places: climbed.places,
                    })}
                  </span>
                )
              }
            />
          </Faces>
        </div>

        <div className="h-[0.5cqh] w-full bg-white/5" aria-hidden="true">
          <div
            className="h-full bg-sky-400/70 transition-[width] duration-500"
            style={{ width: `${progress * 100}%` }}
          />
        </div>
      </div>

      {card && (
        <AwardCard
          key={card.beat}
          data={data}
          board={board}
          team={card.team}
          rank={card.rank}
          medal={medalFor(card.rank, board.score[card.team].solved, medals)}
          leaving={card !== award}
          onGone={() => setLastAward(null)}
        />
      )}

      {state.blackout && (
        <div className="absolute inset-0 z-10 bg-black" aria-hidden="true" />
      )}
      {children}
    </div>
  );
}

export interface StageProps {
  data: ResolverResponse;
  beats: Beat[];
  medals: Medals;
  title: string;
  /** The beat to open at: -1 is the frozen board, before the first press. */
  initialBeat: number;
  /** Whether contestants already see the final board. */
  revealed: boolean;
  onBeat: (beat: number) => void;
  /** Moves the show to a beat from outside the presses. */
  seek?: Seek | null;
  onExit: () => void;
  onPublish: () => void;
}

/**
 * The presentation on one screen: the board full screen, with the
 * presenter's controls docked at the bottom. The controls step aside while
 * the mouse rests, so the projector shows only the board; a clicker or the
 * keyboard drives it either way.
 */
export function Stage({
  data,
  beats,
  medals,
  title,
  initialBeat,
  revealed,
  onBeat,
  seek,
  onExit,
  onPublish,
}: StageProps) {
  const { t } = useTranslation();
  const [hudHidden, setHudHidden] = useState(false);
  const [jumpOpen, setJumpOpen] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  const idle = useIdle(2500);
  const show = useShow({
    data,
    beats,
    initialBeat,
    onBeat,
    hold: jumpOpen || helpOpen,
    seek,
  });
  const { run, setPlaying } = show;

  const openJump = useCallback(() => {
    setPlaying(false);
    setJumpOpen(true);
  }, [setPlaying]);
  const onKey = useCallback(
    (command: Command | null, event: KeyboardEvent) => {
      if (helpOpen && event.key === 'Escape') setHelpOpen(false);
      else if (command === 'jump') openJump();
      else if (command === 'fullscreen') toggleFullscreen();
      else if (command === 'hud') setHudHidden((on) => !on);
      else if (command === 'help') setHelpOpen((on) => !on);
      else if (command) run(command);
    },
    [helpOpen, openJump, run],
  );
  useCommandKeys(onKey, !jumpOpen);
  useLeaveFullscreenOnExit();

  return (
    <div
      className="fixed inset-0 z-40"
      role="application"
      aria-label={t('icpc.results.stage.label')}
      aria-roledescription={t('icpc.results.stage.roleDescription')}
    >
      <StageView
        data={data}
        beats={beats}
        medals={medals}
        title={title}
        state={show.state}
      >
        <div
          className={cn(
            'absolute inset-x-0 bottom-0 z-[6] flex justify-center pb-4 transition-opacity duration-300',
            // Out of the way whenever the pointer rests, so it never sits
            // on the board's last row; a move brings it back.
            hudHidden || idle ? 'pointer-events-none opacity-0' : 'opacity-100',
          )}
        >
          <Hud
            show={show}
            revealed={revealed}
            onJump={openJump}
            onHelp={() => setHelpOpen((on) => !on)}
            onExit={onExit}
            onPublish={onPublish}
          />
        </div>
        {jumpOpen && (
          <JumpDialog
            data={data}
            onClose={() => setJumpOpen(false)}
            onTeam={(team) => {
              setJumpOpen(false);
              show.go(beatOfTeam(beats, data.steps, team) - 1, false, true);
            }}
          />
        )}
        {helpOpen && <ShortcutHelp onClose={() => setHelpOpen(false)} />}
        {show.state.blackout && (
          <button
            type="button"
            className="absolute inset-0 z-10"
            aria-label={t('icpc.results.stage.blackout')}
            onClick={() => run('blackout')}
          />
        )}
      </StageView>
    </div>
  );
}

const LEGEND = [
  ['bg-emerald-500', 'icpc.results.legend.solved'],
  ['bg-emerald-300 ring-2 ring-emerald-100', 'icpc.results.legend.first'],
  ['bg-red-500/80', 'icpc.results.legend.failed'],
  ['bg-amber-400', 'icpc.results.legend.pending'],
] as const;

function Legend({ finished }: { finished: boolean }) {
  const { t } = useTranslation();
  return (
    <>
      {/* Nothing is pending on the final board. */}
      {(finished ? LEGEND.slice(0, 3) : LEGEND).map(([swatch, label]) => (
        <span key={label} className="flex items-center gap-1.5">
          <span className={cn('inline-block h-3 w-3 rounded-sm', swatch)} />
          {t(label)}
        </span>
      ))}
    </>
  );
}

interface BoardViewProps {
  data: ResolverResponse;
  board: Board;
  ranks: number[];
  medals: Medals;
  /** The place being decided, which the cursor band marks; none at the end. */
  cursor: number | null;
  lines: MedalLine[];
  /** The team whose place is final on this press: its rank turns into its medal. */
  settling: number | null;
  armed: { team: number; problem: number } | null;
  resolved: { team: number; problem: number; beat: number } | null;
  movingTeam: number | null;
  /** The cursor's position: where the camera rests. */
  cameraAt: number;
  /** A team climbing on this press, from one position to another. */
  climb: { from: number; to: number } | null;
  /**
   * The climb in words: shown at the foot of the board when the team lands
   * above the screen, and otherwise only announced.
   */
  caption: ReactNode;
  animate: boolean;
  speed: number;
}

const COLOUR_FADES =
  'background-color 500ms ease, box-shadow 500ms ease, border-color 600ms ease';
const LIFT_FADES =
  'background-color 280ms ease-out, box-shadow 450ms ease-out, border-color 600ms ease';

/**
 * A row's colours' fades on a press. A climbing row lights up while its
 * result lands, opaque well before the climb starts, so the rows it passes
 * never show through it, and fades back once it has landed.
 */
function rowTransitions(fade: boolean, lifting: boolean): string {
  if (!fade) return 'none';
  return lifting ? LIFT_FADES : COLOUR_FADES;
}

/**
 * How long a thing that moves between places takes to get to its place
 * now: by how far it goes from the place it had, at the board's pace. A
 * move that is not animated takes none.
 */
function useMoveMs(place: number, animate: boolean, speed: number): number {
  const [last, setLast] = useState({ place, ms: 0 });
  if (last.place !== place) {
    setLast({
      place,
      ms: animate ? moveDuration(place - last.place, speed) : 0,
    });
  }
  return last.place === place ? last.ms : 0;
}

/**
 * The board: absolutely placed rows on a sheet the camera moves. A climb
 * plays as the moving boards plan it (`plan`): the team flies from its
 * place to its new one, lifted over the rows it passes, each of which
 * steps down a place as the climber reaches it; a climb past the top of
 * the screen flies on until it is out of view. Every move keeps one pace
 * and one easing, at most half a row a frame, so no row ever jumps. Only
 * the rows in or near view are in the page, plus those the camera passes
 * on its way.
 */
function BoardView({
  data,
  board,
  ranks,
  medals,
  cursor,
  lines,
  settling,
  armed,
  resolved,
  movingTeam,
  cameraAt,
  climb,
  animate,
  speed,
  caption,
}: BoardViewProps) {
  const { t } = useTranslation();
  const frame = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 1000, height: 600 });
  const count = board.order.length;
  const problems = data.problem_labels.length;

  useLayoutEffect(() => {
    const el = frame.current;
    if (!el) return;
    const measure = () =>
      setSize({ width: el.clientWidth, height: el.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const rowHeight = Math.round(
    Math.max(16, Math.min(84, size.height / SHOWN_ROWS)),
  );
  // On a row's edge too, so the last screen leaves its spare space below.
  const maxTop = Math.max(
    0,
    Math.ceil((count * rowHeight - size.height) / rowHeight) * rowHeight,
  );
  // The camera stops on a row's edge, so no row sits cut in half under the
  // header.
  const topFor = (position: number) =>
    Math.max(
      0,
      Math.min(
        maxTop,
        Math.ceil(((position + 3) * rowHeight - size.height) / rowHeight) *
          rowHeight,
      ),
    );

  // The camera keeps the cursor on the third row from the bottom, as the
  // ICPC resolver does, so the places a team can climb to fill the screen
  // above it. It stays there while a team climbs, so it never darts up and
  // back; a climb past the top of the screen is said in words below.
  const top = topFor(cameraAt);

  // Where the camera was when its last pan ended, and every place it has
  // headed for since: a pan that cuts into another starts wherever the
  // sheet is, so all the rows in that span stay in the page while it glides.
  const [span, setSpan] = useState({ lo: top, hi: top });
  if (top < span.lo || top > span.hi) {
    setSpan({ lo: Math.min(span.lo, top), hi: Math.max(span.hi, top) });
  }
  const panMs = useMoveMs(top / rowHeight, animate, speed);
  const glide = animate && span.lo !== span.hi;
  const still = span.lo === span.hi;
  useEffect(() => {
    if (still) return;
    const id = setTimeout(() => setSpan({ lo: top, hi: top }), panMs + 80);
    return () => clearTimeout(id);
  }, [top, still, panMs]);

  const lo = glide ? span.lo : top;
  const hi = (glide ? span.hi : top) + size.height;
  const first = Math.max(0, Math.floor(lo / rowHeight) - OVERSCAN);
  const last = Math.min(count - 1, Math.ceil(hi / rowHeight) + OVERSCAN);
  const visible: number[] = [];
  for (let p = first; p <= last; p++) visible.push(board.order[p]);
  // Climbers still in the air, each until its flights land.
  const [aloft, setAloft] = useState<ReadonlySet<number>>(new Set());
  const aloftUntil = useRef(new Map<number, symbol>());
  // A climbing team stays in the page all the way up, even off screen.
  for (const team of [movingTeam, ...aloft]) {
    if (team !== null && !visible.includes(team)) visible.push(team);
  }
  // In the page in a fixed order, whatever their places: a row the page
  // moves among its siblings starts its animations again.
  visible.sort((a, b) => a - b);

  // The result lands first, then the team climbs.
  const landMs = LAND_MS / speed;
  const elements = useRef(new Map<number, HTMLElement>());
  const flights = useRef<Animation[]>([]);
  const [flierMs, setFlierMs] = useState(0);
  const climbKey = climb && resolved ? resolved.beat : null;
  useLayoutEffect(() => {
    if (!animate) {
      // A jump or a step back lands at once: nothing flies on to a place
      // the board no longer has.
      for (const flight of flights.current) flight.cancel();
      flights.current = [];
      aloftUntil.current.clear();
      setAloft(new Set());
      return;
    }
    if (climbKey === null || !climb) return;
    // The places every row had before the climb: the climber its old one,
    // each row it passed the one above its own.
    const before = new Map<number, number>();
    for (let p = climb.to + 1; p <= climb.from; p++) {
      before.set(board.order[p], p - 1);
    }
    before.set(board.order[climb.to], climb.from);
    const moves = plan(
      before,
      board.order,
      [top / rowHeight, (top + size.height) / rowHeight],
      speed,
    );
    // A row still flying from a press before lands first and flies on from
    // where it lands: how long until then, and where.
    const pending = new Map<Element, Animation[]>();
    for (const flight of flights.current) {
      const target = (flight.effect as KeyframeEffect | null)?.target;
      if (!target || flight.playState === 'finished') continue;
      pending.set(target, [...(pending.get(target) ?? []), flight]);
    }
    const landing = (el: Element) => {
      let left = 0;
      let at: number | null = null;
      for (const flight of pending.get(el) ?? []) {
        const timing = flight.effect?.getComputedTiming();
        const end = Number(timing?.endTime ?? 0);
        const now = Number(flight.currentTime ?? 0);
        if (end - now < left) continue;
        left = end - now;
        const frames = (flight.effect as KeyframeEffect).getKeyframes();
        at = new DOMMatrixReadOnly(
          String(frames[frames.length - 1]?.transform ?? 'none'),
        ).m42;
      }
      return { left, at };
    };
    // The rows the climber passes keep its time: all wait for it to land.
    const flier = moves.find((move) => move.flies);
    const flierEl = flier && elements.current.get(flier.id);
    const wait = flierEl ? Math.max(0, landing(flierEl).left - landMs) : 0;
    const next: Animation[] = [];
    for (const move of moves) {
      const el = elements.current.get(move.id);
      if (!el) continue;
      const { left, at } = landing(el);
      const from = at ?? move.shownFrom * rowHeight;
      const to = move.shownTo * rowHeight;
      const ms = Math.max(
        move.ms,
        moveDuration((to - from) / rowHeight, speed),
      );
      // Its style holds its new place; the flight plays it there from where
      // it was, and before it starts shows it at its old place.
      next.push(
        el.animate(
          [
            { transform: `translate3d(0, ${from}px, 0)` },
            { transform: `translate3d(0, ${to}px, 0)` },
          ],
          {
            duration: ms,
            delay: Math.max(landMs + wait + move.delayMs, left),
            easing: EASE,
            fill: 'backwards',
          },
        ),
      );
      if (move.flies) setFlierMs(ms);
    }
    // A flight still to land plays over the one that follows it: played
    // again, as far in as it was, it is drawn above the new one.
    const kept: Animation[] = [];
    for (const flights of pending.values()) {
      for (const flight of flights) {
        const effect = flight.effect as KeyframeEffect;
        const again = effect.target?.animate(
          effect.getKeyframes(),
          effect.getTiming(),
        );
        if (!again) continue;
        again.currentTime = flight.currentTime;
        if (flight.playState === 'paused') again.pause();
        flight.cancel();
        kept.push(again);
      }
    }
    flights.current = [...next, ...kept];
    // The climber, and a climber an earlier press sent that is still in
    // the air, stay lifted until every flight they have now has landed,
    // whatever later presses do to the board meanwhile.
    const all = [...next, ...kept];
    const fliers = new Set(aloftUntil.current.keys());
    if (flier) fliers.add(flier.id);
    for (const team of fliers) {
      const el = elements.current.get(team);
      const its = all.filter(
        (flight) => (flight.effect as KeyframeEffect | null)?.target === el,
      );
      if (el === undefined || its.length === 0) continue;
      const token = Symbol(team);
      aloftUntil.current.set(team, token);
      setAloft((now) => new Set(now).add(team));
      void Promise.allSettled(its.map((flight) => flight.finished)).then(() => {
        if (aloftUntil.current.get(team) !== token) return;
        aloftUntil.current.delete(team);
        setAloft((now) => {
          const left = new Set(now);
          left.delete(team);
          return left;
        });
      });
    }
    // Only a new climb plays: the board as it stands is read when it
    // starts.
  }, [climbKey, animate]);
  const register = useCallback((team: number, el: HTMLElement | null) => {
    if (el) elements.current.set(team, el);
    else elements.current.delete(team);
  }, []);

  // The cursor band and the medal lines move from place to place at the
  // board's pace.
  const cursorMs = useMoveMs(cursor ?? 0, animate, speed);
  const keptLines = useKept(lines, (line) => line.tier);

  // The type fits the row's height and, with every problem's column at its
  // narrowest, the board's width (in ems: rank, team, solved, penalty, the
  // problems, and the gaps between them).
  const widthEms = 21 + problems * 2.55;
  const fontSize = Math.round(
    Math.min(rowHeight * 0.36, size.width / widthEms),
  );
  // In pixels of the rows' type, so the header lines up with the rows
  // whatever its own size; the team's name takes what the problems leave.
  const em = (n: number) => `${Math.round(n * fontSize)}px`;
  const columns: CSSProperties = {
    gridTemplateColumns: `${em(3.4)} minmax(${em(10)}, 1fr) ${em(3.2)} ${em(4.4)} repeat(${problems}, minmax(${em(2.2)}, ${em(3.3)}))`,
  };
  const label: CSSProperties = { fontSize: Math.max(8, fontSize * 0.6) };

  return (
    // Isolated, so a climbing row never rises above the award card.
    <div className="relative isolate flex min-h-0 flex-1 flex-col px-[3cqw]">
      <div
        className="grid items-end gap-x-[0.35em] border-b border-l-[0.3em] border-white/10 border-l-transparent px-1 pb-2 font-semibold text-white/50"
        // The rows' type size and padding, so its columns are theirs to
        // the pixel; the labels shrink inside them.
        style={{ ...columns, fontSize }}
      >
        <span className="text-center" style={label}>
          {t('icpc.scoreboard.header.rank')}
        </span>
        <span style={label}>{t('icpc.scoreboard.header.team')}</span>
        <span className="text-center" style={label}>
          {t('icpc.results.header.solved')}
        </span>
        <span className="text-center" style={label}>
          {t('icpc.scoreboard.header.penalty')}
        </span>
        {data.problem_labels.map((name) => (
          <span key={name} className="text-center" style={label}>
            {name}
          </span>
        ))}
      </div>
      <div ref={frame} className="relative min-h-0 flex-1 overflow-hidden">
        <div
          className="icpc-sheet relative will-change-transform"
          style={{
            height: count * rowHeight,
            transform: `translate3d(0, ${-top}px, 0)`,
            transition: glide ? `transform ${panMs}ms ${EASE}` : 'none',
            // Stripes belong to the places, not the teams: rows slide over
            // them.
            backgroundImage: `repeating-linear-gradient(to bottom, rgba(255,255,255,0.028) 0 ${rowHeight}px, transparent ${rowHeight}px ${2 * rowHeight}px)`,
          }}
        >
          {/* The cursor is a place, not a team: a climbing team leaves the
              band and the next one slides into it, so the band never jumps.
              It fades in and out where it stands. */}
          <div
            className="icpc-cursor pointer-events-none absolute inset-x-0 border-l-[0.3em] border-l-sky-400 bg-sky-400/[0.16]"
            style={{
              height: rowHeight,
              transform: `translate3d(0, ${(cursor ?? 0) * rowHeight}px, 0)`,
              // The climbing row carries the highlight while it moves; the
              // empty place it leaves stays plain until the next team.
              opacity: cursor === null || climb ? 0 : 1,
              transition: animate
                ? `transform ${cursorMs}ms ${EASE}, opacity 300ms ease ${climb ? landMs : 0}ms`
                : 'none',
            }}
            aria-hidden="true"
          />
          {/* The medal lines: the places the audience watches teams cross.
              A line moves as the places above it settle, and one nobody
              wins fades where it stands. */}
          {keptLines.map(({ item: { tier, places }, leaving, gone }) => (
            <MedalLineView
              key={tier}
              tier={tier}
              places={places}
              count={count}
              rowHeight={rowHeight}
              fontSize={fontSize}
              animate={animate}
              speed={speed}
              leaving={leaving}
              onGone={gone}
            />
          ))}
          {visible.map((team) => {
            const position = board.position[team];
            const finalRank = board.finalRank[team];
            return (
              <Row
                key={team}
                team={team}
                register={register}
                name={data.teams[team].display_name}
                username={data.teams[team].username}
                rank={ranks[position]}
                medal={
                  finalRank === null
                    ? null
                    : medalFor(finalRank, board.score[team].solved, medals)
                }
                final={finalRank !== null}
                firsts={
                  finalRank !== null &&
                  board.cells[team].some((c) => c?.solved && c.first_solve)
                }
                settling={team === settling}
                score={board.score[team]}
                cells={board.cells[team]}
                columns={columns}
                fontSize={fontSize}
                height={rowHeight}
                top={position * rowHeight}
                lifting={team === movingTeam || aloft.has(team)}
                armedProblem={armed?.team === team ? armed.problem : null}
                resolvedProblem={
                  resolved?.team === team ? resolved.problem : null
                }
                resolvedKey={resolved?.team === team ? resolved.beat : null}
                fade={animate}
                rankDelay={climb ? landMs + flierMs * 0.8 : 0}
              />
            );
          })}
        </div>
        {/* Soft edges where rows run on past the screen: painted over the
            board rather than masking it, so moving rows stay cheap. */}
        <div
          className="pointer-events-none absolute inset-x-0 top-0 z-30 h-[0.6em] bg-gradient-to-b from-[#0b0d12] to-transparent transition-opacity duration-300"
          style={{ fontSize, opacity: top > 0 ? 1 : 0 }}
          aria-hidden="true"
        />
        <div
          className="pointer-events-none absolute inset-x-0 bottom-0 z-30 bg-gradient-to-t from-[#0b0d12] to-transparent transition-opacity duration-300"
          style={{ height: rowHeight, opacity: top < maxTop ? 1 : 0 }}
          aria-hidden="true"
        />
      </div>
      {/* The climb in words, for a screen reader on every climb. */}
      <div aria-live="polite" className="sr-only">
        {caption}
      </div>
      {/* On screen when the team lands above it; it rises in once the team
          is on its way and fades when the next press comes. */}
      <div
        className="pointer-events-none absolute inset-x-0 bottom-[2.5cqh] z-30 grid justify-center"
        aria-hidden="true"
      >
        <Faces
          id={
            caption && climb && resolved && climb.to * rowHeight < top
              ? String(resolved.beat)
              : null
          }
          className="icpc-caption"
        >
          <div
            style={{ animationDelay: `${landMs + flierMs / 2}ms` }}
            className="icpc-rise max-w-[90cqw] truncate rounded-[0.5em] bg-emerald-950/95 px-[1em] py-[0.4em] text-[clamp(13px,2cqw,34px)] font-semibold text-emerald-50 shadow-2xl ring-1 ring-emerald-400/40"
          >
            {caption}
          </div>
        </Faces>
      </div>
    </div>
  );
}

/** A medal line across the board at `places`, its tag in the rank
    column's margin, clear of the ranks and names above and below it. */
function MedalLineView({
  tier,
  places,
  count,
  rowHeight,
  fontSize,
  animate,
  speed,
  leaving,
  onGone,
}: {
  tier: Medal;
  places: number;
  count: number;
  rowHeight: number;
  fontSize: number;
  animate: boolean;
  speed: number;
  leaving: boolean;
  onGone: () => void;
}) {
  const { t } = useTranslation();
  const ms = useMoveMs(places, animate, speed);
  if (places >= count) return null;
  return (
    <div
      className={cn(
        // Over the rows, so a row sliding past or the band never hides the
        // line; under the climbing team only.
        'icpc-line pointer-events-none absolute inset-x-0 top-0 z-10 h-[2px]',
        leaving ? 'icpc-fade-out' : 'icpc-fade-in',
        MEDAL_STYLE[tier].line,
      )}
      style={{
        transform: `translate3d(0, ${places * rowHeight - 1}px, 0)`,
        transition: animate ? `transform ${ms}ms ${EASE}` : 'none',
        fontSize,
      }}
      onAnimationEnd={(event) => {
        if (leaving && event.target === event.currentTarget) onGone();
      }}
      aria-hidden="true"
    >
      <span
        className={cn(
          'absolute left-[0.15em] top-1/2 -translate-y-1/2 whitespace-nowrap rounded-full px-[0.6em] py-[0.12em] text-[0.55em] font-bold leading-tight text-[#1a1408] shadow-[0_0.1em_0.4em_rgba(0,0,0,0.5)]',
          MEDAL_STYLE[tier].tag,
        )}
      >
        {t(`icpc.results.line.${tier}`)}
      </span>
    </div>
  );
}

interface RowProps {
  team: number;
  /** Told the row's element, which a climb flies. */
  register: (team: number, el: HTMLElement | null) => void;
  name: string;
  username: string;
  rank: number;
  medal: Medal | null;
  final: boolean;
  /** Final, with a first solve: the row wears the first-solve badge. */
  firsts: boolean;
  settling: boolean;
  score: { solved: number; penalty: number };
  cells: (ProblemCell | null)[];
  columns: CSSProperties;
  fontSize: number;
  height: number;
  top: number;
  lifting: boolean;
  armedProblem: number | null;
  resolvedProblem: number | null;
  resolvedKey: number | null;
  /** Whether colour changes fade, as on a press, or land at once. */
  fade: boolean;
  /** How long a new rank waits to come in: until the rows have moved. */
  rankDelay: number;
}

/**
 * The wait a figure's change starts after. The wait is the faces' own CSS
 * delay, read from their box: changing it moves every face in the box, so
 * while faces from a change still wait or play, a later change keeps the
 * wait they have rather than cutting them short or pulling them back.
 */
function useHeldDelay(delay: number, value: unknown): number {
  const [held, setHeld] = useState({ value, delay, at: -Infinity });
  if (!Object.is(held.value, value)) {
    const now = performance.now();
    const busy = now < held.at + held.delay + SWAP_MS;
    const wait = busy ? held.delay : delay;
    setHeld({ value, delay: wait, at: now });
    return wait;
  }
  return held.delay;
}

/** How long a figure's face takes to cross, as the stage's CSS plays it. */
const SWAP_MS = 300;

const waits = (ms: number) => ({ '--icpc-delay': `${ms}ms` }) as CSSProperties;

const Row = memo(function Row({
  team,
  register,
  name,
  username,
  rank,
  medal,
  final,
  firsts,
  settling,
  score,
  cells,
  columns,
  fontSize,
  height,
  top,
  lifting,
  armedProblem,
  resolvedProblem,
  resolvedKey,
  fade,
  rankDelay,
}: RowProps) {
  const { t } = useTranslation();
  const solved =
    resolvedProblem !== null && (cells[resolvedProblem]?.solved ?? false);
  const rankWait = useHeldDelay(rankDelay, `${medal}:${final}:${rank}`);
  const solvedWait = useHeldDelay(rankDelay, score.solved);
  const penaltyWait = useHeldDelay(rankDelay, score.penalty);
  const bind = useCallback(
    (el: HTMLDivElement | null) => register(team, el),
    [register, team],
  );
  return (
    <div
      ref={bind}
      className={cn(
        'icpc-row absolute inset-x-0 grid items-center gap-x-[0.35em] border-l-[0.3em] border-l-transparent px-1',
        lifting && 'flying',
        medal && MEDAL_STYLE[medal].edge,
        medal && !lifting && MEDAL_STYLE[medal].tint,
        settling && 'icpc-settle',
        lifting &&
          'z-20 bg-[#10283a] shadow-[0_0_0_1px_rgba(56,189,248,0.45),0_0.3em_1.2em_rgba(56,189,248,0.25)]',
      )}
      style={
        {
          ...columns,
          height,
          fontSize,
          transform: `translate3d(0, ${top}px, 0)`,
          // Its own layer while it flies, so the rows it passes never
          // repaint the board under it.
          willChange: lifting ? 'transform' : undefined,
          transition: rowTransitions(fade, lifting),
        } as CSSProperties
      }
    >
      {resolvedKey !== null && (
        <span
          className="pointer-events-none absolute inset-0 overflow-hidden"
          aria-hidden="true"
        >
          <span
            key={resolvedKey}
            className={cn(
              'icpc-sweep absolute inset-y-0 w-[40%]',
              solved
                ? 'bg-gradient-to-r from-transparent via-emerald-300/25 to-transparent'
                : 'bg-gradient-to-r from-transparent via-red-400/15 to-transparent',
            )}
          />
        </span>
      )}
      <span className="flex justify-center">
        {/* A place turning final firms up its rank, or turns it into its
            medal: the one look crosses into the other. */}
        <span className="swap icpc-rank" style={waits(rankWait)}>
          <Faces
            id={medal ?? (final ? 'final' : 'so-far')}
            className="face"
            as="span"
          >
            {medal ? (
              <span
                className={cn(
                  'flex aspect-square h-[1.7em] items-center justify-center rounded-full font-extrabold',
                  settling && 'icpc-medal-in',
                )}
                style={medalDisc(medal)}
              >
                <Swap value={rank} />
              </span>
            ) : (
              <span
                className={cn(
                  'font-mono tabular-nums',
                  final ? 'font-semibold text-white' : 'text-white/55',
                  settling && 'icpc-rank-in',
                )}
              >
                <Swap value={rank} />
              </span>
            )}
          </Faces>
        </span>
      </span>
      <span className="flex min-w-0 items-center gap-[0.35em]">
        <RowName name={name} username={username} />
        {firsts && !medal && (
          // A first solve is honoured in the row, as the team's place
          // settles; a medal team's card names its first solves instead.
          <span
            className={cn(
              'flex aspect-square h-[1.15em] shrink-0 items-center justify-center rounded-full bg-gradient-to-br from-emerald-200 to-emerald-400 text-emerald-950',
              settling ? 'icpc-badge-in' : 'icpc-fade-in',
            )}
          >
            <Bolt />
            <span className="sr-only">{t('icpc.results.legend.first')}</span>
          </span>
        )}
      </span>
      <span
        className="text-center font-mono text-[1.1em] font-bold tabular-nums"
        style={waits(solvedWait)}
      >
        <Swap value={score.solved} />
      </span>
      <span
        className="text-center font-mono tabular-nums text-white/60"
        style={waits(penaltyWait)}
      >
        <Swap value={score.penalty} />
      </span>
      {cells.map((cell, i) => (
        <Cell
          key={i}
          cell={cell}
          glow={settling && (cell?.first_solve ?? false)}
          armed={armedProblem === i}
          flashKey={resolvedProblem === i ? resolvedKey : null}
        />
      ))}
    </div>
  );
});

/**
 * A team's name in its row, at the row's one size: a long name takes a
 * second line rather than shrinking, so it reads as large as any other.
 */
function RowName({ name, username }: { name: string; username: string }) {
  return (
    <span
      className="icpc-team line-clamp-2 min-w-0 leading-[1.1] [overflow-wrap:anywhere]"
      title={username}
    >
      {name}
    </span>
  );
}

/** Where each spark of a solve flies, in ems from the cell's centre. */
const SPARKS = Array.from({ length: 10 }, (_, i) => {
  const angle = (i / 10) * Math.PI * 2 + 0.3;
  const reach = 1.6 + (i % 3) * 0.45;
  return {
    '--dx': `${(Math.cos(angle) * reach).toFixed(2)}em`,
    '--dy': `${(Math.sin(angle) * reach).toFixed(2)}em`,
  } as CSSProperties;
});

/** What a cell shows: a result that changes crosses into the new one. */
function cellFace(cell: ProblemCell | null): string {
  if (!cell) return 'none';
  if (cell.solved) return 'solved';
  return cell.pending ? 'pending' : `failed-${cell.attempts}`;
}

function Cell({
  cell,
  glow,
  armed,
  flashKey,
}: {
  cell: ProblemCell | null;
  /** A first solve whose team's place just settled. */
  glow: boolean;
  armed: boolean;
  flashKey: number | null;
}) {
  return (
    // The old result leaves as the new one comes in, in the same place: a
    // frozen cell flips into its result, never swapped in one frame.
    <span className="swap icpc-still h-[82%]">
      <Faces id={cellFace(cell)} className="face flex" as="span">
        <CellFace cell={cell} glow={glow} armed={armed} flashKey={flashKey} />
      </Faces>
    </span>
  );
}

function CellFace({
  cell,
  glow,
  armed,
  flashKey,
}: {
  cell: ProblemCell | null;
  glow: boolean;
  armed: boolean;
  flashKey: number | null;
}) {
  const base =
    'icpc-cell relative flex h-full w-full flex-col items-center justify-center rounded-[0.3em] font-mono leading-none tabular-nums';
  if (!cell) return <span className={cn(base, 'bg-white/[0.03]')} />;
  if (cell.solved) {
    return (
      <span
        key={flashKey ?? 'solved'}
        className={cn(
          base,
          flashKey !== null && 'icpc-flip',
          glow && 'icpc-first-glow',
          cell.first_solve
            ? 'bg-gradient-to-br from-emerald-200 to-emerald-400 text-emerald-950 ring-2 ring-emerald-100'
            : 'bg-gradient-to-br from-emerald-400 to-emerald-600 text-emerald-950',
        )}
      >
        <span className="text-[0.85em] font-bold">
          {cell.attempts > 0 ? `+${cell.attempts}` : '+'}
        </span>
        <span className="mt-[0.15em] text-[0.6em] opacity-80">{cell.time}</span>
        {flashKey !== null && (
          <span
            className="pointer-events-none absolute inset-0"
            aria-hidden="true"
          >
            {SPARKS.map((style, i) => (
              <span
                key={i}
                className="icpc-spark absolute left-1/2 top-1/2 h-[0.32em] w-[0.32em] rounded-full bg-emerald-200"
                style={style}
              />
            ))}
          </span>
        )}
      </span>
    );
  }
  if (cell.pending) {
    return (
      <span
        className={cn(
          base,
          // The glint runs on its own layer, so picking the cell, which
          // closes a ring on it and pulses it, never cuts the glint short.
          'icpc-pending overflow-hidden bg-amber-400 text-amber-950',
          armed && 'icpc-armed',
        )}
      >
        <span className="text-[0.9em] font-bold">?</span>
        <span className="mt-[0.15em] text-[0.55em] opacity-80">
          {cell.attempts > 0 ? `-${cell.attempts} ` : ''}({cell.pending})
        </span>
      </span>
    );
  }
  return (
    <span
      key={flashKey ?? 'failed'}
      className={cn(
        base,
        flashKey !== null && 'icpc-shake',
        'bg-gradient-to-br from-red-500 to-red-700 text-white',
      )}
    >
      <span className="text-[0.85em] font-bold">-{cell.attempts}</span>
    </span>
  );
}

/** A deterministic scatter in [0, 1): the same confetti every time. */
const scatter = (n: number) => {
  const x = Math.sin(n * 12.9898) * 43758.5453;
  return x - Math.floor(x);
};

/** Foil, mostly gold: the medals' metals, not a party's colours. */
const FOILS = [
  'linear-gradient(135deg, #FFF6D5, #E5B83B 45%, #9C6D12)',
  'linear-gradient(135deg, #FFF6D5, #F2C94C 50%, #B8860B)',
  'linear-gradient(135deg, #FFF3C4, #D9A52C 55%, #8A6212)',
  'linear-gradient(135deg, #FFFFFF, #E9DFC6 50%, #B8A27A)',
  'linear-gradient(135deg, #FFFFFF, #D5DBE3 50%, #8D97A3)',
];

/**
 * Gold and silver foil thrown up from both bottom corners and drifting down
 * over the whole stage, once, for the moments that earn it: `burst` of the
 * `pieces` fly from the corners, the rest fall from the top. Each flake
 * sways and turns over as it falls, catching the light. Only transforms and
 * opacity move, so it holds its frame rate on a venue's laptop.
 */
function Confetti({ pieces, burst }: { pieces: number; burst: number }) {
  const items = useMemo(
    () =>
      Array.from({ length: pieces }, (_, i) => {
        const size = 0.7 + scatter(i + 501) * 0.9;
        const thrown = i < burst;
        const left = thrown && i % 2 === 0;
        // A thrown flake rises to its apex, then falls past the bottom.
        const reach = 15 + scatter(i + 1201) * 60;
        const fall: Record<string, string> = thrown
          ? {
              [left ? 'left' : 'right']: '-1cqw',
              bottom: '-3cqh',
              '--delay': `${(scatter(i + 101) * 0.5).toFixed(2)}s`,
              '--dur': `${(3.2 + scatter(i + 201) * 2.2).toFixed(2)}s`,
              '--x': `${((left ? 1 : -1) * reach).toFixed(1)}cqw`,
              '--y': `${(-(55 + scatter(i + 1301) * 45)).toFixed(1)}cqh`,
              '--x2': `${((left ? 1 : -1) * (reach + 4 + scatter(i + 301) * 14)).toFixed(1)}cqw`,
            }
          : {
              left: `${(scatter(i + 1) * 100).toFixed(2)}%`,
              top: '-4cqh',
              '--delay': `${(0.6 + scatter(i + 101) * 2.2).toFixed(2)}s`,
              '--dur': `${(3.6 + scatter(i + 201) * 2.6).toFixed(2)}s`,
              '--drift': `${((scatter(i + 301) - 0.5) * 10).toFixed(1)}cqw`,
            };
        return {
          thrown,
          fall,
          sway: {
            '--sway': `${(0.6 + scatter(i + 601) * 1.6).toFixed(2)}cqw`,
            animationDuration: `${(1.4 + scatter(i + 701) * 1.4).toFixed(2)}s`,
            animationDelay: `${(-scatter(i + 801) * 2).toFixed(2)}s`,
          },
          flake: {
            width: `${size.toFixed(2)}cqw`,
            height: `${(size * (scatter(i + 901) < 0.6 ? 1.7 : 1)).toFixed(2)}cqw`,
            background: FOILS[Math.floor(scatter(i + 401) * FOILS.length)],
            animationDuration: `${(0.7 + scatter(i + 1001) * 1.1).toFixed(2)}s`,
            animationDelay: `${(-scatter(i + 1101) * 1.5).toFixed(2)}s`,
          },
        };
      }),
    [pieces, burst],
  );
  return (
    <div
      className="icpc-confetti pointer-events-none absolute inset-0 overflow-hidden"
      aria-hidden="true"
    >
      {items.map(({ thrown, fall, sway, flake }, i) => (
        <span
          key={i}
          className={cn(
            'absolute',
            thrown ? 'icpc-confetti-thrown' : 'icpc-confetti-piece',
          )}
          style={fall as CSSProperties}
        >
          <span
            className="icpc-confetti-sway block"
            style={sway as CSSProperties}
          >
            <span
              className="icpc-confetti-flake block rounded-[0.08cqw] shadow-[0_0_0.4cqw_rgba(255,224,138,0.35)]"
              style={flake as CSSProperties}
            />
          </span>
        </span>
      ))}
    </div>
  );
}

function AwardCard({
  data,
  board,
  team,
  rank,
  medal,
  leaving,
  onGone,
}: {
  data: ResolverResponse;
  board: Board;
  team: number;
  rank: number;
  medal: Medal | null;
  /** Fading out, the board already moving on beneath it. */
  leaving: boolean;
  /** Its fade out has ended. */
  onGone: () => void;
}) {
  const { t } = useTranslation();
  const { list } = useFormat();
  const firsts = board.cells[team]
    .map((cell, i) => (cell?.solved && cell.first_solve ? i : -1))
    .filter((i) => i >= 0)
    .map((i) => data.problem_labels[i]);
  const score = board.score[team];
  const heading =
    rank === 1
      ? t('icpc.results.award.champion')
      : medal
        ? t(`icpc.results.award.${medal}`)
        : t('icpc.results.award.firstSolve');
  const champion = rank === 1;
  const accent = medal ? MEDAL_ACCENT[medal] : '#34D399';
  const line = (delay: number): CSSProperties => ({
    animationDelay: `${delay}ms`,
  });
  return (
    // A band over the top of the dimmed board, as the ICPC resolver lays its
    // award over the team's photo: the place, the name, the citation. The
    // camera keeps the team low on the screen, so its row stays in view.
    <div
      className={cn(
        'icpc-award-layer absolute inset-0 z-[5] bg-gradient-to-b from-black/90 via-black/60 to-black/20',
        leaving ? 'icpc-award-out' : 'icpc-dim-in',
      )}
      aria-hidden={leaving || undefined}
      onAnimationEnd={(event) => {
        if (leaving && event.target === event.currentTarget) onGone();
      }}
    >
      {/* The champion gets the biggest; a gold medal its own. */}
      {champion ? (
        <Confetti pieces={300} burst={180} />
      ) : (
        medal === 'gold' && <Confetti pieces={160} burst={110} />
      )}
      <div
        className={cn(
          // The wipe is the entrance only: leaving, the bar fades whole.
          !leaving && 'icpc-award',
          'icpc-award-card absolute inset-x-0 top-[15cqh] z-[6] flex flex-wrap items-center gap-x-[3cqw] gap-y-[2cqh] overflow-hidden bg-[#0d1016] py-[3.4cqh] pl-[5cqw] pr-[4cqw] shadow-[0_2cqh_8cqh_rgba(0,0,0,0.55)]',
          champion && 'py-[4.6cqh]',
        )}
        style={{
          borderLeft: `1.1cqw solid ${accent}`,
          backgroundImage: `linear-gradient(90deg, ${accent}26, transparent 45%)`,
        }}
      >
        {/* The light catches the band once as it lands. */}
        <span
          className="icpc-sweep pointer-events-none absolute inset-y-0 left-0 w-1/3 -skew-x-12 bg-gradient-to-r from-transparent via-white/[0.09] to-transparent"
          style={{ animationDelay: '450ms' }}
          aria-hidden="true"
        />
        <span
          className={cn(
            'icpc-medal-in relative flex aspect-square shrink-0 items-center justify-center overflow-hidden rounded-full font-black',
            champion ? 'h-[22cqh] text-[8cqh]' : 'h-[16cqh] text-[6.4cqh]',
            !medal &&
              'bg-gradient-to-br from-emerald-100 to-emerald-400 text-emerald-950 shadow-[0_1cqh_4cqh_rgba(0,0,0,0.5)]',
          )}
          style={{
            ...(medal ? medalDisc(medal) : null),
            animationDelay: '250ms',
          }}
          aria-hidden="true"
        >
          {champion ? <Trophy /> : medal ? rank : <Bolt />}
        </span>
        <div className="flex min-w-0 flex-1 basis-[40cqw] flex-col gap-[0.6cqh] text-left">
          <p
            className={cn(
              'icpc-line-in font-black',
              champion
                ? 'icpc-shimmer text-[clamp(18px,2.6cqw,48px)]'
                : 'text-[clamp(14px,1.9cqw,34px)]',
            )}
            style={{ ...line(320), color: champion ? undefined : accent }}
          >
            {heading}
          </p>
          <div className="icpc-line-in" style={line(400)}>
            <FitName name={data.teams[team].display_name} big={champion} />
          </div>
        </div>
        {/* The citation as figures, each under its own label. */}
        <dl
          className="icpc-line-in flex shrink-0 items-stretch gap-[2.4cqw] border-l border-white/15 pl-[2.6cqw]"
          style={line(480)}
        >
          {/* The tile shows a medal's place; the heading names the champion. */}
          {!medal && !champion && (
            <Stat label={t('icpc.results.award.stat.rank')} value={rank} />
          )}
          <Stat
            label={t('icpc.results.award.stat.solved')}
            value={score.solved}
          />
          <Stat
            label={t('icpc.results.award.stat.penalty')}
            value={score.penalty}
          />
          {firsts.length > 0 && (
            <div className="flex flex-col justify-between gap-[0.8cqh]">
              <dt className="text-[clamp(10px,1.1cqw,20px)] font-semibold text-emerald-300/80">
                {t('icpc.results.award.stat.first')}
              </dt>
              <dd className="flex gap-[0.5cqw]" aria-label={list(firsts)}>
                {firsts.map((label) => (
                  <span
                    key={label}
                    className="flex h-[5.2cqh] min-w-[5.2cqh] items-center justify-center rounded-[0.8cqh] bg-emerald-300 px-[0.6cqw] text-[clamp(14px,1.9cqw,34px)] font-black text-emerald-950"
                    aria-hidden="true"
                  >
                    {label}
                  </span>
                ))}
              </dd>
            </div>
          )}
        </dl>
      </div>
    </div>
  );
}

/** One figure of an award's citation, under its label. */
function Stat({ label, value }: { label: string; value: number }) {
  return (
    <div className="flex flex-col justify-between gap-[0.8cqh]">
      <dt className="text-[clamp(10px,1.1cqw,20px)] font-semibold text-white/50">
        {label}
      </dt>
      <dd className="text-[clamp(18px,3.2cqw,58px)] font-bold leading-none tabular-nums text-white">
        {value}
      </dd>
    </div>
  );
}

/**
 * A team's name on its award card: on one line, shrunk to fit if it must, so
 * a long name never leaves its last word or character alone on a line. A
 * name too long to read on one line wraps evenly instead.
 */
function FitName({ name, big }: { name: string; big: boolean }) {
  const box = useRef<HTMLHeadingElement>(null);
  const text = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    const inner = text.current;
    if (!el || !inner) return;
    const fit = () => {
      el.style.setProperty('--fit', '1');
      el.style.whiteSpace = 'nowrap';
      const scale = Math.min(1, el.clientWidth / inner.offsetWidth || 1);
      const wrap = scale < MIN_NAME_SCALE;
      el.style.setProperty('--fit', String(wrap ? MIN_NAME_SCALE : scale));
      el.style.whiteSpace = wrap ? 'normal' : 'nowrap';
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(el);
    // A font that loads late changes the name's width but not the box's.
    document.fonts?.addEventListener('loadingdone', fit);
    return () => {
      observer.disconnect();
      document.fonts?.removeEventListener('loadingdone', fit);
    };
  }, [name]);
  return (
    <h2
      ref={box}
      className={cn(
        'relative w-full font-black leading-[1.1] [overflow-wrap:anywhere] [text-wrap:balance]',
        big
          ? 'text-[calc(clamp(32px,6.2cqw,110px)*var(--fit,1))]'
          : 'text-[calc(clamp(28px,5cqw,90px)*var(--fit,1))]',
      )}
    >
      <span ref={text}>{name}</span>
    </h2>
  );
}

/** The mark of a first solve. */
function Bolt() {
  return (
    <svg
      viewBox="0 0 24 24"
      className="h-[55%] w-[55%]"
      fill="currentColor"
      aria-hidden="true"
    >
      <path d="M13.5 2 4 14h6.5L9.5 22 20 9.5h-6.6L13.5 2Z" />
    </svg>
  );
}

/** The champion's cup, drawn in the medal's own colour. */
function Trophy() {
  return (
    <svg
      viewBox="0 0 24 24"
      className="h-[58%] w-[58%]"
      fill="currentColor"
      aria-hidden="true"
    >
      <path d="M7 3h10v2h3v2.5A4.5 4.5 0 0 1 16.3 12a5.5 5.5 0 0 1-3.3 2.9V17h2.5a1.5 1.5 0 0 1 1.5 1.5V21H7v-2.5A1.5 1.5 0 0 1 8.5 17H11v-2.1A5.5 5.5 0 0 1 7.7 12 4.5 4.5 0 0 1 4 7.5V5h3V3Zm10 4v3.2A2.5 2.5 0 0 0 18 7.5V7h-1ZM6 7v.5a2.5 2.5 0 0 0 1 2.7V7H6Z" />
    </svg>
  );
}

interface HudProps {
  show: ShowControls;
  revealed: boolean;
  onJump: () => void;
  onHelp: () => void;
  onExit: () => void;
  onPublish: () => void;
}

/** The presenter's controls. */
export function Hud({
  show,
  revealed,
  onJump,
  onHelp,
  onExit,
  onPublish,
}: HudProps) {
  const { t } = useTranslation();
  const { state, total, playing, finished, current } = show;
  const { beat, resting, speed } = state;
  const awaitingAward = playing && current?.kind === 'award';
  const onBack = show.back;
  const onNext = show.next;
  const onPlay = () => show.setPlaying((on) => !on);
  const onSpeed = show.setSpeed;
  const button =
    'rounded-md px-3 py-1.5 text-sm font-medium text-white/85 hover:bg-white/10 focus-visible:outline-2 focus-visible:outline-sky-400 disabled:opacity-40';
  return (
    <div
      role="toolbar"
      aria-label={t('icpc.results.hud.label')}
      className="flex flex-wrap items-center gap-1 rounded-xl bg-zinc-900/95 p-1.5 shadow-2xl ring-1 ring-white/10"
    >
      <button type="button" className={button} onClick={onExit}>
        {t('icpc.results.hud.exit')}
      </button>
      <span className="mx-1 h-5 w-px bg-white/10" />
      <button
        type="button"
        className={button}
        onClick={onBack}
        disabled={beat < 0}
        aria-keyshortcuts="ArrowLeft PageUp"
      >
        {t('icpc.results.hud.back')}
      </button>
      <button
        type="button"
        className="rounded-md bg-sky-400 px-4 py-1.5 text-sm font-semibold text-[#0b0d12] hover:bg-sky-300 focus-visible:outline-2 focus-visible:outline-white disabled:opacity-40"
        onClick={onNext}
        disabled={finished}
        aria-keyshortcuts="ArrowRight PageDown Space"
      >
        {resting ? t('icpc.results.hud.begin') : t('icpc.results.hud.next')}
      </button>
      <button
        type="button"
        className={button}
        onClick={onPlay}
        disabled={finished}
        aria-pressed={playing}
        aria-keyshortcuts="P"
      >
        {playing ? t('icpc.results.hud.pause') : t('icpc.results.hud.play')}
      </button>
      <div
        role="radiogroup"
        aria-label={t('icpc.results.hud.speed')}
        className="flex rounded-md bg-white/5 p-0.5"
      >
        {SPEEDS.map((s) => (
          <button
            key={s}
            type="button"
            role="radio"
            aria-checked={speed === s}
            className={cn(
              'rounded px-2 py-1 font-mono text-xs',
              speed === s ? 'bg-white/15 text-white' : 'text-white/55',
            )}
            onClick={() => onSpeed(s)}
          >
            {s}×
          </button>
        ))}
      </div>
      <button
        type="button"
        className={button}
        onClick={onJump}
        aria-keyshortcuts="J"
      >
        {t('icpc.results.hud.jump')}
      </button>
      <button
        type="button"
        className={button}
        onClick={onHelp}
        aria-keyshortcuts="?"
        aria-label={t('icpc.results.hud.shortcuts')}
      >
        ?
      </button>
      {finished && !revealed && (
        <>
          <span className="mx-1 h-5 w-px bg-white/10" />
          <button
            type="button"
            className="rounded-md bg-emerald-400 px-3 py-1.5 text-sm font-semibold text-emerald-950 hover:bg-emerald-300"
            onClick={onPublish}
          >
            {t('icpc.scoreboard.reveal')}
          </button>
        </>
      )}
      <span className="ml-2 mr-1 font-mono text-xs tabular-nums text-white/50">
        {awaitingAward
          ? t('icpc.results.hud.awaitingAward')
          : t('icpc.results.hud.left', {
              count: Math.max(0, total - beat - 1),
            })}
      </span>
    </div>
  );
}

/** How many teams the jump list shows before asking to narrow it. */
const JUMP_LIMIT = 50;

/**
 * Jumps to a team by name. It lists teams alphabetically, never by result,
 * so the list itself gives nothing away on the projector.
 */
export function JumpDialog({
  data,
  onClose,
  onTeam,
}: {
  data: ResolverResponse;
  onClose: () => void;
  onTeam: (team: number) => void;
}) {
  const { t, locale } = useTranslation();
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);
  const sorted = useMemo(() => {
    const collator = new Intl.Collator(locale, { sensitivity: 'base' });
    return data.teams
      .map((team, index) => ({ ...team, index }))
      .sort((a, b) => collator.compare(a.display_name, b.display_name));
  }, [data.teams, locale]);
  const needle = query.trim().toLocaleLowerCase(locale);
  const found = needle
    ? sorted.filter(
        (team) =>
          team.display_name.toLocaleLowerCase(locale).includes(needle) ||
          team.username.toLocaleLowerCase(locale).includes(needle),
      )
    : sorted;
  const matches = found.slice(0, JUMP_LIMIT);
  const pick = matches[Math.min(active, matches.length - 1)];
  return (
    <div
      className="absolute inset-0 z-20 flex items-start justify-center bg-black/60 pt-[14cqh]"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t('icpc.results.jump.title')}
        className="w-[min(92cqw,34rem)] overflow-hidden rounded-xl bg-zinc-900 text-white shadow-2xl ring-1 ring-white/10"
        onClick={(e) => e.stopPropagation()}
      >
        <input
          ref={input}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setActive(0);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Escape') onClose();
            else if (e.key === 'ArrowDown') {
              e.preventDefault();
              setActive((a) => Math.min(a + 1, matches.length - 1));
            } else if (e.key === 'ArrowUp') {
              e.preventDefault();
              setActive((a) => Math.max(a - 1, 0));
            } else if (e.key === 'Enter' && pick) onTeam(pick.index);
          }}
          placeholder={t('icpc.results.jump.placeholder')}
          aria-label={t('icpc.results.jump.placeholder')}
          className="w-full border-b border-white/10 bg-transparent px-4 py-3 text-base outline-none placeholder:text-white/40"
        />
        <p className="px-4 pt-2 text-xs text-white/50">
          {t('icpc.results.jump.hint')}
        </p>
        <ul className="max-h-[50cqh] overflow-y-auto p-1.5" role="listbox">
          {matches.length === 0 && (
            <li className="px-3 py-2 text-sm text-white/50">
              {t('icpc.results.jump.none')}
            </li>
          )}
          {matches.map((team, i) => (
            <li key={team.index} role="option" aria-selected={pick === team}>
              <button
                type="button"
                className={cn(
                  'flex w-full items-baseline justify-between gap-3 rounded-md px-3 py-2 text-left text-sm',
                  pick === team ? 'bg-sky-400/20' : 'hover:bg-white/5',
                )}
                onMouseEnter={() => setActive(i)}
                onClick={() => onTeam(team.index)}
              >
                <span className="truncate font-medium">
                  {team.display_name}
                </span>
                <span className="shrink-0 font-mono text-xs text-white/40">
                  {team.username}
                </span>
              </button>
            </li>
          ))}
        </ul>
        {found.length > matches.length && (
          <p className="border-t border-white/10 px-4 py-2 text-xs text-white/50">
            {t('icpc.results.jump.more', {
              shown: matches.length,
              total: found.length,
            })}
          </p>
        )}
      </div>
    </div>
  );
}

export function ShortcutHelp({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation();
  const rows: [string, string][] = [
    ['→  PageDown  Space', t('icpc.results.keys.next')],
    ['←  PageUp', t('icpc.results.keys.back')],
    ['P', t('icpc.results.keys.play')],
    ['+  −', t('icpc.results.keys.speed')],
    ['J', t('icpc.results.keys.jump')],
    ['B  .', t('icpc.results.keys.blackout')],
    ['F', t('icpc.results.keys.fullscreen')],
    ['H', t('icpc.results.keys.hud')],
  ];
  return (
    <div
      className="absolute inset-0 z-20 flex items-center justify-center bg-black/60"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t('icpc.results.keys.title')}
        className="w-[min(92cqw,28rem)] rounded-xl bg-zinc-900 p-5 text-white shadow-2xl ring-1 ring-white/10"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 className="mb-3 text-base font-semibold">
          {t('icpc.results.keys.title')}
        </h2>
        <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2 text-sm">
          {rows.map(([keys, label]) => (
            <div key={keys} className="contents">
              <dt className="font-mono text-white/70">{keys}</dt>
              <dd>{label}</dd>
            </div>
          ))}
        </dl>
      </div>
    </div>
  );
}
