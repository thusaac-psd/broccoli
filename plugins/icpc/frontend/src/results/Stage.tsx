import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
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
    ms =
      (!step.cell?.solved
        ? DELAY_MS.failed
        : climb > 0
          ? Math.max(
              DELAY_MS.solvedMove,
              LAND_MS + moveDuration(climb, 1) + 300,
            )
          : DELAY_MS.solvedStay) + DELAY_MS.deselect;
  } else {
    // A team with nothing pending is still visited, as the resolver does.
    ms = selects
      ? selects + DELAY_MS.selectProblem + DELAY_MS.deselect
      : DELAY_MS.deselect;
  }
  return ms / speed;
}

/**
 * How long a move across `rows` rows takes at `speed`: about the square
 * root of the rows in seconds, as the ICPC resolver moves its rows, so one
 * row takes a second and a long climb stays easy to follow.
 */
export function moveDuration(rows: number, speed: number): number {
  return Math.min(3200, 1000 * Math.sqrt(Math.max(1, Math.abs(rows)))) / speed;
}

/** One easing for every move, slow in and slow out, so nothing lurches. */
const EASE = 'cubic-bezier(0.4, 0, 0.2, 1)';

/** How far ahead of the camera's window rows are kept in the page. */
const OVERSCAN = 4;

/** Above this many rows, a pan jumps instead of gliding past every row. */
const MAX_GLIDE_ROWS = 200;
/** The smallest an award card's team name shrinks to before it wraps. */
const MIN_NAME_SCALE = 0.6;

export const MEDAL_STYLE: Record<
  Medal,
  {
    /** The medal's colour, used flat. */
    face: string;
    /** Type set on it. */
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
    face: '#d4a72c',
    ink: '#241a04',
    edge: 'border-l-[#d4a72c]',
    line: 'bg-[#d4a72c]',
    tag: 'bg-[#d4a72c]',
    text: 'text-[#d4a72c]',
    tint: 'bg-[#d4a72c]/[0.08]',
  },
  silver: {
    face: '#b9c0c9',
    ink: '#1b2027',
    edge: 'border-l-[#b9c0c9]',
    line: 'bg-[#b9c0c9]',
    tag: 'bg-[#b9c0c9]',
    text: 'text-[#b9c0c9]',
    tint: 'bg-[#b9c0c9]/[0.07]',
  },
  bronze: {
    face: '#b87333',
    ink: '#1f1004',
    edge: 'border-l-[#b87333]',
    line: 'bg-[#b87333]',
    tag: 'bg-[#b87333]',
    text: 'text-[#b87333]',
    tint: 'bg-[#b87333]/[0.08]',
  },
};

/** A medal as a solid block in its colour, the place set in it. */
export function medalDisc(medal: Medal): CSSProperties {
  const { face, ink } = MEDAL_STYLE[medal];
  return { background: face, color: ink, borderRadius: '2px' };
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
}: {
  data: ResolverResponse;
  beats: Beat[];
  initialBeat: number;
  onBeat: (beat: number) => void;
  hold: boolean;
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

  return (
    <div
      className="icpc-stage relative h-full w-full overflow-hidden select-none"
      style={{ containerType: 'size' }}
    >
      <div className="absolute inset-0 flex flex-col">
        <header className="flex items-end justify-between gap-6 px-[3cqw] pt-[2.2cqh] pb-[1.4cqh]">
          <div className="min-w-0">
            <p className="text-[clamp(12px,1.3cqw,24px)] text-[var(--icpc-paper-3)]">
              {finished
                ? t('icpc.results.stage.final')
                : t('icpc.results.stage.kicker')}
            </p>
            <h1 className="truncate text-[clamp(16px,2.6cqw,48px)] font-semibold leading-tight">
              {title}
            </h1>
          </div>
          <div className="flex shrink-0 items-center gap-[1.4cqw] pb-1 text-[clamp(12px,1.3cqw,24px)] text-[var(--icpc-paper-2)]">
            <Legend finished={finished} />
          </div>
        </header>

        <BoardView
          data={data}
          board={board}
          ranks={ranks}
          medals={medals}
          cursor={finished ? null : position}
          lines={lines}
          settling={
            animate && current?.kind === 'finalize' && step?.kind === 'finalize'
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
            animate && current?.kind === 'resolve' && step?.kind === 'reveal'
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

        <div
          className="h-[0.4cqh] w-full bg-[var(--icpc-ink-3)]"
          aria-hidden="true"
        >
          <div
            className="h-full bg-[var(--icpc-paper-3)] transition-[width] duration-300"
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
  ['bg-[var(--icpc-solved)]', 'icpc.results.legend.solved'],
  ['bg-[var(--icpc-first)]', 'icpc.results.legend.first'],
  ['bg-[var(--icpc-rejected)]', 'icpc.results.legend.failed'],
  ['bg-[var(--icpc-pending)]', 'icpc.results.legend.pending'],
] as const;

function Legend({ finished }: { finished: boolean }) {
  const { t } = useTranslation();
  return (
    <>
      {/* Nothing is pending on the final board. */}
      {(finished ? LEGEND.slice(0, 3) : LEGEND).map(([swatch, label]) => (
        <span key={label} className="flex items-center gap-[0.4em]">
          <span
            className={cn(
              'inline-block h-[0.8em] w-[0.8em] rounded-[2px]',
              swatch,
            )}
          />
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
  'background-color 300ms ease-out, border-color 300ms ease-out';
const LIFT_FADES =
  'background-color 200ms ease-out, border-color 300ms ease-out';

/**
 * A row's transitions: its move, and its colours' fades on a press. A
 * climbing row turns opaque at once, so the rows it passes never show
 * through it, and fades back once it has landed.
 */
function rowTransitions(move: string, fade: boolean, lifting: boolean): string {
  // Lifting, the row lights up while its result lands, and is opaque well
  // before the climb starts.
  const colours = lifting ? LIFT_FADES : COLOUR_FADES;
  if (move === 'none') return fade ? colours : 'none';
  return fade ? `${move}, ${colours}` : move;
}

/**
 * The board: absolutely placed rows on a sheet the camera moves, so every
 * motion is a transform with one easing: rows sliding, a team climbing and
 * the camera panning glide together. Only the rows in or near view are in
 * the page, plus those the camera passes on its way.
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

  // About thirteen rows fill a projector, whatever its resolution.
  const rowHeight = Math.round(Math.max(16, Math.min(84, size.height / 13)));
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
  const panRows = Math.max(top - span.lo, span.hi - top) / rowHeight;
  const glide = animate && panRows > 0 && panRows <= MAX_GLIDE_ROWS;
  const panMs = glide ? moveDuration(panRows, speed) : 0;
  const still = span.lo === span.hi;
  useEffect(() => {
    if (still) return;
    const id = setTimeout(() => setSpan({ lo: top, hi: top }), panMs + 80);
    return () => clearTimeout(id);
  }, [top, still, panMs]);

  const climbMs = climb ? moveDuration(climb.from - climb.to, speed) : 0;
  const lo = glide ? span.lo : top;
  const hi = (glide ? span.hi : top) + size.height;
  const first = Math.max(0, Math.floor(lo / rowHeight) - OVERSCAN);
  const last = Math.min(count - 1, Math.ceil(hi / rowHeight) + OVERSCAN);
  const visible: number[] = [];
  for (let p = first; p <= last; p++) visible.push(board.order[p]);
  // A climbing team stays in the page all the way up, even off screen.
  if (movingTeam !== null && !visible.includes(movingTeam)) {
    visible.push(movingTeam);
  }
  // In the page in a fixed order, whatever their places: a row the page
  // moves among its siblings loses its transition and jumps, so a team
  // passed by a climber would snap down instead of sliding.
  visible.sort((a, b) => a - b);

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
  const label: CSSProperties = { fontSize: Math.max(12, fontSize * 0.7) };
  const ease = EASE;
  // The result lands first, then the team climbs.
  const landMs = LAND_MS / speed;
  const rowTransition =
    animate && climb ? `transform ${climbMs}ms ${ease} ${landMs}ms` : 'none';

  return (
    // Isolated, so a climbing row never rises above the award card.
    <div className="relative isolate flex min-h-0 flex-1 flex-col px-[3cqw]">
      <div
        className="grid items-end gap-x-[0.35em] border-b-2 border-l-[0.3em] border-b-[var(--icpc-rule)] border-l-transparent px-1 pb-2 text-[var(--icpc-paper-3)]"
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
          className="relative will-change-transform"
          style={{
            height: count * rowHeight,
            transform: `translate3d(0, ${-top}px, 0)`,
            transition: glide ? `transform ${panMs}ms ${ease}` : 'none',
            // Stripes belong to the places, not the teams: rows slide over
            // them.
            backgroundImage: `repeating-linear-gradient(to bottom, var(--icpc-ink) 0 ${rowHeight}px, var(--icpc-ink-2) ${rowHeight}px ${2 * rowHeight}px)`,
          }}
        >
          {/* The cursor is a place, not a team: a climbing team leaves the
              band and the next one slides into it, so the band never jumps. */}
          {cursor !== null && (
            <div
              className="pointer-events-none absolute inset-x-0 border-l-[0.3em] border-l-[var(--icpc-paper)] bg-[var(--icpc-ink-3)]"
              style={{
                height: rowHeight,
                transform: `translate3d(0, ${cursor * rowHeight}px, 0)`,
                // The climbing row carries the highlight while it moves; the
                // empty place it leaves stays plain until the next team.
                opacity: climb ? 0 : 1,
                transition: animate
                  ? `transform ${moveDuration(1, speed)}ms ${ease}, opacity 300ms ease ${climb ? landMs : 0}ms`
                  : 'none',
              }}
              aria-hidden="true"
            />
          )}
          {/* The medal lines: the places the audience watches teams cross. */}
          {lines.map(({ tier, places }) => {
            if (places >= count) return null;
            return (
              <div
                key={tier}
                className={cn(
                  // Over the rows, so a row sliding past or the band
                  // never hides the line; under the climbing team only.
                  'pointer-events-none absolute inset-x-0 z-10 h-[3px]',
                  MEDAL_STYLE[tier].line,
                )}
                style={{ top: places * rowHeight - 1, fontSize }}
                aria-hidden="true"
              >
                <span
                  className={cn(
                    // In the rank column's margin, clear of the ranks and names above
                    // and below it.
                    'absolute left-[0.15em] top-1/2 -translate-y-1/2 whitespace-nowrap rounded-[2px] px-[0.5em] py-[0.1em] text-[max(12px,0.6em)] font-semibold leading-tight text-[var(--icpc-ink)]',
                    MEDAL_STYLE[tier].tag,
                  )}
                >
                  {t(`icpc.results.line.${tier}`)}
                </span>
              </div>
            );
          })}
          {visible.map((team) => {
            const position = board.position[team];
            const finalRank = board.finalRank[team];
            return (
              <Row
                key={team}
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
                lifting={team === movingTeam}
                armedProblem={armed?.team === team ? armed.problem : null}
                resolvedProblem={
                  resolved?.team === team ? resolved.problem : null
                }
                resolvedKey={resolved?.team === team ? resolved.beat : null}
                transition={rowTransition}
                fade={animate}
                rankDelay={climb ? landMs + climbMs * 0.8 : 0}
              />
            );
          })}
        </div>
        {/* Soft edges where rows run on past the screen: painted over the
            board rather than masking it, so moving rows stay cheap. */}
        <div
          className="pointer-events-none absolute inset-x-0 top-0 z-30 h-[2px] bg-[var(--icpc-rule)] transition-opacity duration-300"
          style={{ opacity: top > 0 ? 1 : 0 }}
          aria-hidden="true"
        />
        <div
          className="pointer-events-none absolute inset-x-0 bottom-0 z-30 h-[2px] bg-[var(--icpc-rule)] transition-opacity duration-300"
          style={{ opacity: top < maxTop ? 1 : 0 }}
          aria-hidden="true"
        />
      </div>
      <div
        aria-live="polite"
        className={cn(
          'pointer-events-none absolute inset-x-0 bottom-[2.5cqh] z-30 flex justify-center',
          !(climb && climb.to * rowHeight < top) && 'sr-only',
        )}
      >
        {caption && (
          <div
            style={{ animationDelay: `${landMs + climbMs / 2}ms` }}
            className="icpc-rise max-w-[90cqw] truncate rounded-[2px] border-l-[0.3em] border-l-[var(--icpc-solved)] bg-[var(--icpc-ink-3)] px-[1em] py-[0.4em] text-[clamp(14px,2cqw,36px)] text-[var(--icpc-paper)]"
          >
            {caption}
          </div>
        )}
      </div>
    </div>
  );
}

interface RowProps {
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
  transition: string;
  /** Whether colour changes fade, as on a press, or land at once. */
  fade: boolean;
  /** How long a new rank waits to roll in: until the rows have moved. */
  rankDelay: number;
}

const Row = memo(function Row({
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
  transition,
  fade,
  rankDelay,
}: RowProps) {
  const { t } = useTranslation();
  return (
    <div
      className={cn(
        'absolute inset-x-0 grid items-center gap-x-[0.35em] border-l-[0.3em] border-l-transparent px-1',
        medal && MEDAL_STYLE[medal].edge,
        medal && !lifting && MEDAL_STYLE[medal].tint,
        settling && 'icpc-settle',
        lifting && 'z-20 border-l-[var(--icpc-paper)] bg-[var(--icpc-ink-3)]',
      )}
      style={{
        ...columns,
        height,
        fontSize,
        transform: `translate3d(0, ${top}px, 0)`,
        // Its own layer while it moves, so the sliding rows never repaint
        // the board under them.
        willChange: transition === 'none' ? undefined : 'transform',
        // The lift's colours fade in and out instead of snapping, whatever
        // the move's own transition.
        transition: rowTransitions(transition, fade, lifting),
      }}
    >
      <span className="flex justify-center">
        {medal ? (
          <span
            className={cn(
              'flex h-[1.5em] min-w-[1.7em] items-center justify-center px-[0.2em] font-semibold',
              settling && 'icpc-medal-in',
            )}
            style={medalDisc(medal)}
          >
            <Rolling value={rank} roll={fade} delay={rankDelay} />
          </span>
        ) : (
          <span
            className={cn(
              'transition-colors duration-300',
              final
                ? 'font-semibold text-[var(--icpc-paper)]'
                : 'text-[var(--icpc-paper-3)]',
            )}
          >
            <Rolling value={rank} roll={fade} delay={rankDelay} />
          </span>
        )}
      </span>
      <span className="flex min-w-0 items-center gap-[0.35em]">
        <RowName name={name} username={username} fontSize={fontSize} />
        {firsts && !medal && (
          // A first solve is honoured in the row, as the team's place
          // settles; a medal team's card names its first solves instead.
          <span
            className={cn(
              'flex aspect-square h-[1.15em] shrink-0 items-center justify-center rounded-[2px] bg-[var(--icpc-first)] text-[var(--icpc-first-ink)]',
              settling && 'icpc-badge-in',
            )}
          >
            <Bolt />
            <span className="sr-only">{t('icpc.results.legend.first')}</span>
          </span>
        )}
      </span>
      <span className="text-center text-[1.1em] font-semibold">
        <Rolling value={score.solved} roll={fade} />
      </span>
      <span className="text-center text-[var(--icpc-paper-2)]">
        <Rolling value={score.penalty} roll={fade} />
      </span>
      {cells.map((cell, i) => (
        <Cell
          key={i}
          cell={cell}
          armed={armedProblem === i}
          flashKey={resolvedProblem === i ? resolvedKey : null}
        />
      ))}
    </div>
  );
});

/**
 * A number that rolls to its new value instead of jumping: the old one
 * slides out, the new one slides in, after `delay` ms (a rank waits for its
 * row to land). Still when `roll` is off, as on a jump.
 */
function Rolling({
  value,
  roll,
  delay = 0,
}: {
  value: number;
  roll: boolean;
  delay?: number;
}) {
  const [shown, setShown] = useState<{
    value: number;
    prev: number | null;
    key: number;
  }>({ value, prev: null, key: 0 });
  if (shown.value !== value) {
    setShown({ value, prev: shown.value, key: shown.key + 1 });
  }
  if (!roll || shown.prev === null) return <>{value}</>;
  const timing: CSSProperties = { animationDelay: `${delay}ms` };
  // Both values centred in one cell while they roll; once the old one is
  // gone, the new one takes its own width, so a "6" after an "11" sits as
  // centred as any other single digit.
  return (
    <span className="relative inline-grid justify-items-center overflow-hidden">
      <span
        key={`out-${shown.key}`}
        className="icpc-roll-out col-start-1 row-start-1"
        style={timing}
        onAnimationEnd={() =>
          setShown((now) =>
            now.key === shown.key ? { ...now, prev: null } : now,
          )
        }
        aria-hidden="true"
      >
        {shown.prev}
      </span>
      <span
        key={`in-${shown.key}`}
        className="icpc-roll-in col-start-1 row-start-1"
        style={timing}
      >
        {value}
      </span>
    </span>
  );
}

/** The smallest a long team name shrinks to in its row before it is cut. */
const MIN_ROW_NAME_SCALE = 0.72;

/**
 * A team's name in its row: shrunk to fit when it is long, so two teams of
 * one school that differ only at the end stay told apart.
 */
function RowName({
  name,
  username,
  fontSize,
}: {
  name: string;
  username: string;
  fontSize: number;
}) {
  const box = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.fontSize = '';
    const scale = el.clientWidth / el.scrollWidth || 1;
    if (scale < 1) {
      el.style.fontSize = `${Math.max(MIN_ROW_NAME_SCALE, scale)}em`;
    }
  }, [name, fontSize]);
  return (
    <span ref={box} className="min-w-0 truncate" title={username}>
      {name}
    </span>
  );
}

/**
 * A problem's result in a team's row. Flat, in the verdict's colour; a
 * result that lands on this press lights once (`flashKey`).
 */
function Cell({
  cell,
  armed,
  flashKey,
}: {
  cell: ProblemCell | null;
  armed: boolean;
  flashKey: number | null;
}) {
  const base =
    'relative flex h-[82%] flex-col items-center justify-center rounded-[2px] leading-none';
  if (!cell) return <span className={cn(base, 'bg-white/[0.03]')} />;
  const flash = flashKey !== null && 'icpc-flash';
  if (cell.solved) {
    return (
      <span
        key={flashKey ?? 'solved'}
        className={cn(
          base,
          flash,
          cell.first_solve
            ? 'bg-[var(--icpc-first)] text-[var(--icpc-first-ink)]'
            : 'bg-[var(--icpc-solved)] text-[var(--icpc-paper)]',
        )}
      >
        <span className="text-[0.85em] font-semibold">
          {cell.attempts > 0 ? `+${cell.attempts}` : '+'}
        </span>
        <span className="mt-[0.15em] text-[0.65em]">{cell.time}</span>
      </span>
    );
  }
  if (cell.pending) {
    return (
      <span
        className={cn(
          base,
          'bg-[var(--icpc-pending)] text-[var(--icpc-paper)]',
          armed && 'icpc-armed',
        )}
      >
        <span className="text-[0.9em] font-semibold">?</span>
        <span className="mt-[0.15em] text-[0.65em]">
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
        flash,
        'bg-[var(--icpc-rejected)] text-[var(--icpc-paper)]',
      )}
    >
      <span className="text-[0.85em] font-semibold">-{cell.attempts}</span>
    </span>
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
  const accent = medal ? MEDAL_STYLE[medal].face : 'var(--icpc-first)';
  const line = (delay: number): CSSProperties => ({
    animationDelay: `${delay}ms`,
  });
  return (
    // A band over the top of the dimmed board, as the ICPC resolver lays its
    // award over the team's photo: the place, the name, the citation. The
    // camera keeps the team low on the screen, so its row stays in view.
    <div
      className={cn(
        'absolute inset-0 z-[5] bg-[var(--icpc-scrim)]',
        leaving ? 'icpc-award-out' : 'icpc-dim-in',
      )}
      aria-hidden={leaving || undefined}
      onAnimationEnd={(event) => {
        if (leaving && event.target === event.currentTarget) onGone();
      }}
    >
      <div
        className={cn(
          // The wipe is the entrance only: leaving, the bar fades whole.
          !leaving && 'icpc-award',
          'absolute inset-x-0 top-[15cqh] z-[6] flex flex-wrap items-center gap-x-[3cqw] gap-y-[2cqh] overflow-hidden bg-[var(--icpc-ink)] py-[3.4cqh] pl-[5cqw] pr-[4cqw]',
          champion && 'py-[4.6cqh]',
        )}
        style={{ borderLeft: `1.1cqw solid ${accent}` }}
      >
        <span
          className={cn(
            'icpc-medal-in relative flex aspect-square shrink-0 items-center justify-center overflow-hidden font-semibold',
            champion ? 'h-[22cqh] text-[11cqh]' : 'h-[16cqh] text-[8cqh]',
            !medal &&
              'rounded-[2px] bg-[var(--icpc-first)] text-[var(--icpc-first-ink)]',
          )}
          style={{
            ...(medal ? medalDisc(medal) : null),
            animationDelay: '250ms',
          }}
          aria-hidden="true"
        >
          {medal || champion ? rank : <Bolt />}
        </span>
        <div className="flex min-w-0 flex-1 basis-[40cqw] flex-col gap-[0.6cqh] text-left">
          <p
            className={cn(
              'icpc-line-in font-semibold',
              champion
                ? 'text-[clamp(18px,2.6cqw,48px)]'
                : 'text-[clamp(14px,2cqw,36px)]',
            )}
            style={{ ...line(320), color: accent }}
          >
            {heading}
          </p>
          <div className="icpc-line-in" style={line(400)}>
            <FitName name={data.teams[team].display_name} big={champion} />
          </div>
        </div>
        {/* The citation as figures, each under its own label. */}
        <dl
          className="icpc-line-in flex shrink-0 items-stretch gap-[2.4cqw] border-l-2 border-[var(--icpc-rule)] pl-[2.6cqw]"
          style={line(480)}
        >
          <Stat label={t('icpc.results.award.stat.rank')} value={rank} />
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
              <dt className="text-[clamp(12px,1.3cqw,24px)] text-[var(--icpc-paper-3)]">
                {t('icpc.results.award.stat.first')}
              </dt>
              <dd className="flex gap-[0.5cqw]" aria-label={list(firsts)}>
                {firsts.map((label) => (
                  <span
                    key={label}
                    className="flex h-[5.2cqh] min-w-[5.2cqh] items-center justify-center rounded-[2px] bg-[var(--icpc-first)] px-[0.6cqw] text-[clamp(14px,2cqw,36px)] font-semibold text-[var(--icpc-first-ink)]"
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
      <dt className="text-[clamp(12px,1.3cqw,24px)] text-[var(--icpc-paper-3)]">
        {label}
      </dt>
      <dd className="text-[clamp(18px,3.2cqw,58px)] font-semibold leading-none text-[var(--icpc-paper)]">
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
        'relative w-full font-semibold leading-[1.1] [overflow-wrap:anywhere] [text-wrap:balance]',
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
