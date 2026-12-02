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
  type Medals,
  type ResolverResponse,
  seek,
} from './board';
import {
  type Command,
  commandOf,
  type ShowState,
  type Speed,
  SPEEDS,
} from './show';

/** How long auto-play holds each beat at 1x, in ms. */
const HOLD_MS: Record<Beat['kind'], number> = {
  arm: 900,
  resolve: 1500,
  finalize: 700,
  award: 0,
};

/** How long a row takes to move, at 1x. */
const MOVE_MS = 1100;

export const MEDAL_STYLE: Record<Medal, { disc: string; edge: string }> = {
  gold: { disc: '#E5B83B', edge: 'border-l-[#E5B83B]' },
  silver: { disc: '#C3CAD3', edge: 'border-l-[#C3CAD3]' },
  bronze: { disc: '#CD8A4E', edge: 'border-l-[#CD8A4E]' },
};

export interface ShowControls {
  state: ShowState;
  playing: boolean;
  total: number;
  finished: boolean;
  /** The beat shown, unless the board rests before the first press. */
  current: Beat | null;
  next: () => void;
  back: () => void;
  go: (beat: number, animated: boolean) => void;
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
  const step = current ? data.steps[current.step] : null;

  const go = useCallback(
    (target: number, animated: boolean) =>
      setState((s) => ({
        ...s,
        beat: Math.max(-1, Math.min(total, target)),
        resting: false,
        animate: animated,
      })),
    [total],
  );
  const next = useCallback(() => {
    if (blackout) setState((s) => ({ ...s, blackout: false }));
    else go(beat + 1, true);
  }, [blackout, go, beat]);
  const back = useCallback(() => {
    setPlaying(false);
    // Resting, back shows the beat the board rests on.
    go(resting ? beat : beat - 1, false);
  }, [go, beat, resting]);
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
    const kind = current?.kind ?? 'finalize';
    if (kind === 'award') return;
    const moved =
      step?.kind === 'reveal' && current?.kind === 'resolve'
        ? step.from !== step.to
        : false;
    const wait = (HOLD_MS[kind] + (moved ? MOVE_MS : 0)) / speed;
    const id = setTimeout(() => go(beat + 1, true), wait);
    return () => clearTimeout(id);
  }, [playing, hold, blackout, finished, current, step, speed, beat, go]);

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
    const listener = (event: KeyboardEvent) => {
      if (event.altKey || event.ctrlKey || event.metaKey) return;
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
  const { beat, resting, animate, speed } = state;
  const total = beats.length;

  // The board follows the beat; seeking to where it already is is free.
  seek(board, data.steps, appliedAt(beats, beat, data.steps.length));
  const ranks = displayRanks(board);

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

  const lastEvent =
    current?.kind === 'resolve' && step?.kind === 'reveal'
      ? {
          name: data.teams[step.team].display_name,
          label: data.problem_labels[step.problem],
          solved: step.cell?.solved ?? false,
          rank: ranks[step.to],
          climbed: step.from - step.to,
        }
      : null;

  const progress =
    total === 0 ? 1 : Math.max(0, Math.min(1, (beat + 1) / total));

  return (
    <div
      className="relative h-full w-full overflow-hidden bg-[#0b0d12] text-white select-none"
      style={{ containerType: 'size' }}
    >
      <div className="absolute inset-0 flex flex-col">
        <header className="flex items-end justify-between gap-6 px-[3cqw] pt-[2.2cqh] pb-[1.4cqh]">
          <div className="min-w-0">
            <p className="text-[clamp(9px,1.1cqw,16px)] font-semibold uppercase tracking-[0.25em] text-sky-300/80">
              {finished
                ? t('icpc.results.stage.final')
                : t('icpc.results.stage.kicker')}
            </p>
            <h1 className="truncate text-[clamp(14px,2.6cqw,44px)] font-bold leading-tight">
              {title}
            </h1>
          </div>
          <div className="flex shrink-0 items-center gap-4 pb-1 text-[clamp(9px,1cqw,15px)] text-white/60">
            <Legend />
          </div>
        </header>

        <BoardView
          data={data}
          board={board}
          ranks={ranks}
          medals={medals}
          focusTeam={finished ? null : (step?.team ?? null)}
          armed={
            current?.kind === 'arm' && step?.kind === 'reveal'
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
          animate={animate}
          speed={speed}
        />

        <div className="h-[0.5cqh] w-full bg-white/5" aria-hidden="true">
          <div
            className="h-full bg-sky-400/70 transition-[width] duration-500"
            style={{ width: `${progress * 100}%` }}
          />
        </div>
      </div>

      {/* The latest result, in words, for teams that climb off screen. */}
      <div
        aria-live="polite"
        className="pointer-events-none absolute left-1/2 bottom-[11cqh] -translate-x-1/2"
      >
        {lastEvent && (
          <div
            key={beat}
            className={cn(
              'icpc-rise whitespace-nowrap rounded-full px-[1.2em] py-[0.45em] text-[clamp(11px,1.5cqw,24px)] font-semibold shadow-2xl ring-1',
              lastEvent.solved
                ? 'bg-emerald-950/95 text-emerald-100 ring-emerald-400/40'
                : 'bg-zinc-900/95 text-zinc-200 ring-white/15',
            )}
          >
            {lastEvent.solved
              ? lastEvent.climbed > 0
                ? t('icpc.results.stage.solvedClimbs', {
                    team: lastEvent.name,
                    label: lastEvent.label,
                    rank: lastEvent.rank,
                    places: lastEvent.climbed,
                  })
                : t('icpc.results.stage.solvedStays', {
                    team: lastEvent.name,
                    label: lastEvent.label,
                  })
              : t('icpc.results.stage.notSolved', {
                  team: lastEvent.name,
                  label: lastEvent.label,
                })}
          </div>
        )}
      </div>

      {current?.kind === 'award' && step?.kind === 'finalize' && (
        <AwardCard
          key={beat}
          data={data}
          board={board}
          team={step.team}
          rank={step.rank}
          medal={medalFor(step.rank, medals)}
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
  const show = useShow({ data, beats, initialBeat, onBeat, hold: jumpOpen });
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
            hudHidden || (idle && !show.finished && !show.state.resting)
              ? 'pointer-events-none opacity-0'
              : 'opacity-100',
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
              show.go(beatOfTeam(beats, data.steps, team) - 1, false);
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

function Legend() {
  const { t } = useTranslation();
  return (
    <>
      {LEGEND.map(([swatch, label]) => (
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
  focusTeam: number | null;
  armed: { team: number; problem: number } | null;
  resolved: { team: number; problem: number; beat: number } | null;
  movingTeam: number | null;
  cameraAt: number;
  animate: boolean;
  speed: number;
}

/**
 * The board: absolutely placed rows, so a row moves by its transform alone,
 * and only the rows in view (plus one on its way) are in the page.
 */
function BoardView({
  data,
  board,
  ranks,
  medals,
  focusTeam,
  armed,
  resolved,
  movingTeam,
  cameraAt,
  animate,
  speed,
}: BoardViewProps) {
  const { t } = useTranslation();
  const scroller = useRef<HTMLDivElement>(null);
  const [viewport, setViewport] = useState({
    width: 1000,
    height: 600,
    top: 0,
  });
  const [moving, setMoving] = useState<number | null>(null);
  const count = board.order.length;
  const problems = data.problem_labels.length;

  // About thirteen rows fill a projector, whatever its resolution.
  const rowHeight = Math.round(
    Math.max(16, Math.min(84, viewport.height / 13)),
  );
  const moveMs = MOVE_MS / speed;

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const measure = () =>
      setViewport({
        width: el.clientWidth,
        height: el.clientHeight,
        top: el.scrollTop,
      });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // The camera keeps the cursor a little below the middle, so the places
  // still to be decided fill the screen above it.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const top = Math.max(
      0,
      Math.min(
        count * rowHeight - el.clientHeight,
        cameraAt * rowHeight - el.clientHeight * 0.62 + rowHeight / 2,
      ),
    );
    el.scrollTo({ top, behavior: animate ? 'smooth' : 'auto' });
  }, [cameraAt, rowHeight, count, animate]);

  // A team that climbs stays in the page until it lands, even off screen.
  useEffect(() => {
    if (movingTeam === null) return;
    setMoving(movingTeam);
    const id = setTimeout(() => setMoving(null), moveMs + 150);
    return () => clearTimeout(id);
  }, [movingTeam, moveMs]);

  const onScroll = () => {
    const el = scroller.current;
    if (el)
      setViewport({
        width: el.clientWidth,
        height: el.clientHeight,
        top: el.scrollTop,
      });
  };

  const first = Math.max(0, Math.floor(viewport.top / rowHeight) - 6);
  const last = Math.min(
    count - 1,
    Math.ceil((viewport.top + viewport.height) / rowHeight) + 6,
  );
  const visible: number[] = [];
  for (let p = first; p <= last; p++) visible.push(board.order[p]);
  if (moving !== null && !visible.includes(moving)) visible.push(moving);

  // The type fits the row's height and, with every problem's column at its
  // narrowest, the board's width (in ems: rank, team, solved, penalty, the
  // problems, and the gaps between them).
  const widthEms = 21 + problems * 2.55;
  const fontSize = Math.round(
    Math.min(rowHeight * 0.36, viewport.width / widthEms),
  );
  // In pixels of the rows' type, so the header lines up with the rows
  // whatever its own size; the team's name takes what the problems leave.
  const em = (n: number) => `${Math.round(n * fontSize)}px`;
  const columns: CSSProperties = {
    gridTemplateColumns: `${em(3.4)} minmax(${em(10)}, 1fr) ${em(3.2)} ${em(4.4)} repeat(${problems}, minmax(${em(2.2)}, ${em(3.3)}))`,
  };

  return (
    // Isolated, so a climbing row never rises above the award card.
    <div className="relative isolate flex min-h-0 flex-1 flex-col px-[3cqw]">
      <div
        className="grid items-end gap-x-[0.35em] border-b border-white/10 pb-2 text-[clamp(11px,1cqw,16px)] font-semibold uppercase tracking-wider text-white/50"
        style={{ ...columns, fontSize: Math.max(8, fontSize * 0.6) }}
      >
        <span className="text-center">{t('icpc.scoreboard.header.rank')}</span>
        <span>{t('icpc.scoreboard.header.team')}</span>
        <span className="text-center">{t('icpc.results.header.solved')}</span>
        <span className="text-center">
          {t('icpc.scoreboard.header.penalty')}
        </span>
        {data.problem_labels.map((label) => (
          <span key={label} className="text-center">
            {label}
          </span>
        ))}
      </div>
      <div
        ref={scroller}
        onScroll={onScroll}
        className="relative min-h-0 flex-1 overflow-hidden"
      >
        <div className="relative" style={{ height: count * rowHeight }}>
          {visible.map((team) => {
            const position = board.position[team];
            const finalRank = board.finalRank[team];
            return (
              <Row
                key={team}
                name={data.teams[team].display_name}
                username={data.teams[team].username}
                rank={ranks[position]}
                medal={finalRank === null ? null : medalFor(finalRank, medals)}
                final={finalRank !== null}
                score={board.score[team]}
                cells={board.cells[team]}
                columns={columns}
                fontSize={fontSize}
                height={rowHeight}
                top={position * rowHeight}
                focused={team === focusTeam}
                lifting={team === moving}
                armedProblem={armed?.team === team ? armed.problem : null}
                resolvedProblem={
                  resolved?.team === team ? resolved.problem : null
                }
                resolvedKey={resolved?.team === team ? resolved.beat : null}
                transition={
                  animate
                    ? `transform ${moveMs}ms cubic-bezier(0.22, 0.9, 0.24, 1)`
                    : 'none'
                }
              />
            );
          })}
        </div>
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
  score: { solved: number; penalty: number };
  cells: (ProblemCell | null)[];
  columns: CSSProperties;
  fontSize: number;
  height: number;
  top: number;
  focused: boolean;
  lifting: boolean;
  armedProblem: number | null;
  resolvedProblem: number | null;
  resolvedKey: number | null;
  transition: string;
}

const Row = memo(function Row({
  name,
  username,
  rank,
  medal,
  final,
  score,
  cells,
  columns,
  fontSize,
  height,
  top,
  focused,
  lifting,
  armedProblem,
  resolvedProblem,
  resolvedKey,
  transition,
}: RowProps) {
  return (
    <div
      className={cn(
        'absolute inset-x-0 grid items-center gap-x-[0.35em] border-l-[0.3em] border-l-transparent px-1',
        focused ? 'border-l-sky-400 bg-sky-400/20' : 'odd:bg-white/[0.025]',
        medal && MEDAL_STYLE[medal].edge,
        lifting && 'z-20 bg-sky-400/25 shadow-[0_0_2em_rgba(56,189,248,0.35)]',
      )}
      style={{
        ...columns,
        height,
        fontSize,
        transform: `translateY(${top}px)`,
        transition,
      }}
    >
      <span className="flex justify-center">
        {medal ? (
          <span
            className="flex aspect-square h-[1.6em] items-center justify-center rounded-full font-bold text-[#0b0d12]"
            style={{ background: MEDAL_STYLE[medal].disc }}
          >
            {rank}
          </span>
        ) : (
          <span
            className={cn(
              'font-mono tabular-nums',
              final ? 'font-semibold text-white' : 'text-white/55',
            )}
          >
            {rank}
          </span>
        )}
      </span>
      <span className="min-w-0 truncate font-semibold" title={username}>
        {name}
      </span>
      <span className="text-center font-mono text-[1.1em] font-bold tabular-nums">
        {score.solved}
      </span>
      <span className="text-center font-mono tabular-nums text-white/60">
        {score.penalty}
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
    'flex h-[82%] flex-col items-center justify-center rounded-[0.3em] font-mono leading-none tabular-nums';
  if (!cell) return <span className={cn(base, 'bg-white/[0.03]')} />;
  const flash = flashKey !== null ? 'icpc-flip' : undefined;
  if (cell.solved) {
    return (
      <span
        key={flashKey ?? 'solved'}
        className={cn(
          base,
          flash,
          cell.first_solve
            ? 'bg-emerald-300 text-emerald-950 ring-2 ring-emerald-100'
            : 'bg-emerald-500 text-emerald-950',
        )}
      >
        <span className="text-[0.85em] font-bold">
          {cell.attempts > 0 ? `+${cell.attempts}` : '+'}
        </span>
        <span className="mt-[0.15em] text-[0.6em] opacity-80">{cell.time}</span>
      </span>
    );
  }
  if (cell.pending) {
    return (
      <span
        className={cn(
          base,
          'bg-amber-400 text-amber-950',
          armed && 'icpc-armed ring-[0.15em] ring-white',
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
      className={cn(base, flash, 'bg-red-500/75 text-white')}
    >
      <span className="text-[0.85em] font-bold">-{cell.attempts}</span>
    </span>
  );
}

function AwardCard({
  data,
  board,
  team,
  rank,
  medal,
}: {
  data: ResolverResponse;
  board: Board;
  team: number;
  rank: number;
  medal: Medal | null;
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
  return (
    <div className="absolute inset-0 z-[5] flex items-center justify-center bg-black/55 backdrop-blur-[2px]">
      <div className="icpc-award flex w-[min(80cqw,62rem)] flex-col items-center gap-[2.2cqh] rounded-[2cqh] bg-[#11151d] px-[4cqw] py-[5cqh] text-center shadow-[0_2cqh_8cqh_rgba(0,0,0,0.6)] ring-1 ring-white/10">
        {medal ? (
          <span
            className="flex aspect-square h-[12cqh] items-center justify-center rounded-full text-[5cqh] font-black text-[#0b0d12] shadow-[inset_0_-0.6cqh_0_rgba(0,0,0,0.18)]"
            style={{ background: MEDAL_STYLE[medal].disc }}
            aria-hidden="true"
          >
            {rank}
          </span>
        ) : (
          <span
            className="flex aspect-square h-[10cqh] items-center justify-center rounded-full bg-emerald-300 text-[4.5cqh] font-black text-emerald-950"
            aria-hidden="true"
          >
            {t('icpc.results.award.firstBadge')}
          </span>
        )}
        <p className="text-[clamp(14px,1.8cqw,30px)] font-semibold uppercase tracking-[0.3em] text-sky-300">
          {heading}
        </p>
        <h2 className="max-w-full break-words text-[clamp(28px,5cqw,84px)] font-black leading-[1.05]">
          {data.teams[team].display_name}
        </h2>
        <p className="text-[clamp(14px,1.6cqw,28px)] text-white/70">
          {t('icpc.results.award.summary', {
            rank,
            solved: score.solved,
            penalty: score.penalty,
          })}
        </p>
        {firsts.length > 0 && (
          <p className="rounded-full bg-emerald-400/15 px-5 py-1.5 text-[clamp(13px,1.4cqw,24px)] font-semibold text-emerald-200">
            {t('icpc.results.award.firstTo', { labels: list(firsts) })}
          </p>
        )}
      </div>
    </div>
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
            {t('icpc.results.publish.action')}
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
        <p className="mt-4 text-xs text-white/50">
          {t('icpc.results.keys.clicker')}
        </p>
      </div>
    </div>
  );
}
