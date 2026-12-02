import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import {
  appliedAt,
  type Beat,
  beatOfTeam,
  createBoard,
  displayRanks,
  medalFor,
  type Medals,
  type ResolverResponse,
  seek,
} from './board';
import {
  type Command,
  showChannel,
  type ToAudience,
  type ToPresenter,
} from './show';
import {
  Hud,
  JumpDialog,
  ShortcutHelp,
  StageView,
  useCommandKeys,
  useShow,
} from './Stage';

/** How many presses ahead the presenter sees. */
const LOOKAHEAD = 6;

export interface PresenterConsoleProps {
  contestId: number;
  data: ResolverResponse;
  beats: Beat[];
  medals: Medals;
  title: string;
  initialBeat: number;
  revealed: boolean;
  onBeat: (beat: number) => void;
  /** Opens the audience screen again, from a click. */
  onReopen: () => void;
  onExit: () => void;
  onPublish: () => void;
}

/**
 * The presenter's screen while the audience screen shows the board on the
 * projector: what the audience sees, what the next presses will reveal
 * (results included, so nothing surprises the presenter on stage), and the
 * controls. The audience screen only mirrors this window's state.
 */
export function PresenterConsole({
  contestId,
  data,
  beats,
  medals,
  title,
  initialBeat,
  revealed,
  onBeat,
  onReopen,
  onExit,
  onPublish,
}: PresenterConsoleProps) {
  const { t } = useTranslation();
  const [jumpOpen, setJumpOpen] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  const [audience, setAudience] = useState<{
    width: number;
    height: number;
  } | null>(null);
  const show = useShow({ data, beats, initialBeat, onBeat, hold: jumpOpen });
  const { run, setPlaying, state } = show;

  const openJump = useCallback(() => {
    setPlaying(false);
    setJumpOpen(true);
  }, [setPlaying]);
  const onCommand = useCallback(
    (command: Command) => {
      if (command === 'jump') openJump();
      else if (command === 'help') setHelpOpen((on) => !on);
      else run(command);
    },
    [openJump, run],
  );
  const onKey = useCallback(
    (command: Command | null, event: KeyboardEvent) => {
      if (helpOpen && event.key === 'Escape') setHelpOpen(false);
      else if (command && command !== 'fullscreen' && command !== 'hud') {
        onCommand(command);
      }
    },
    [helpOpen, onCommand],
  );
  useCommandKeys(onKey, !jumpOpen);

  // The audience screen asks for the show when it opens (or reloads), and
  // passes on the clicker presses it receives.
  const channel = useRef<BroadcastChannel | null>(null);
  const latest = useRef({ data, beats, medals, title, state });
  latest.current = { data, beats, medals, title, state };
  const commandRef = useRef(onCommand);
  commandRef.current = onCommand;
  useEffect(() => {
    const bc = showChannel(contestId);
    if (!bc) return;
    channel.current = bc;
    const send = (message: ToAudience) => bc.postMessage(message);
    const setup = () => {
      const { state: now, ...rest } = latest.current;
      send({ type: 'setup', setup: rest, state: now });
    };
    bc.onmessage = (event: MessageEvent<ToPresenter>) => {
      const message = event.data;
      switch (message.type) {
        case 'hello':
          setup();
          setAudience({ width: message.width, height: message.height });
          break;
        case 'size':
          setAudience({ width: message.width, height: message.height });
          break;
        case 'command':
          commandRef.current(message.command);
          break;
        case 'bye':
          setAudience(null);
          break;
        default:
          message satisfies never;
      }
    };
    setup();
    return () => {
      bc.close();
      channel.current = null;
    };
  }, [contestId]);
  useEffect(() => {
    channel.current?.postMessage({ type: 'state', state } satisfies ToAudience);
  }, [state]);

  const aspect = audience ? audience.width / audience.height : 16 / 9;

  return (
    <div
      className="fixed inset-0 z-40 flex flex-col bg-zinc-950 text-white"
      role="application"
      aria-label={t('icpc.results.console.label')}
    >
      <header className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-white/10 px-5 py-3">
        <div className="min-w-0 flex-1 basis-48">
          <p className="text-xs font-semibold uppercase tracking-[0.2em] text-sky-300/80">
            {t('icpc.results.console.kicker')}
          </p>
          <h1 className="truncate text-lg font-semibold">{title}</h1>
        </div>
        <Hud
          show={show}
          revealed={revealed}
          onJump={openJump}
          onHelp={() => setHelpOpen((on) => !on)}
          onExit={onExit}
          onPublish={onPublish}
        />
        <AudienceStatus connected={audience !== null} onReopen={onReopen} />
      </header>

      <div className="grid min-h-0 flex-1 gap-5 p-5 lg:grid-cols-[minmax(0,1fr)_22rem]">
        <section
          aria-label={t('icpc.results.console.mirror')}
          className="flex min-h-0 flex-col gap-3"
        >
          <p className="text-xs font-medium text-white/50">
            {t('icpc.results.console.mirror')}
          </p>
          <div
            className="flex min-h-[12rem] flex-1 items-start justify-center"
            style={{ containerType: 'size' }}
          >
            <div
              className="overflow-hidden rounded-lg ring-1 ring-white/15"
              style={{
                aspectRatio: String(aspect),
                width: `min(100cqw, ${100 * aspect}cqh)`,
              }}
              aria-hidden="true"
            >
              <StageView
                data={data}
                beats={beats}
                medals={medals}
                title={title}
                state={state}
              />
            </div>
          </div>
        </section>

        <Lookahead
          data={data}
          beats={beats}
          medals={medals}
          beat={state.beat}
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
    </div>
  );
}

function AudienceStatus({
  connected,
  onReopen,
}: {
  connected: boolean;
  onReopen: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div
      className="flex flex-1 basis-48 items-center justify-end gap-3 text-sm"
      aria-live="polite"
    >
      <span className="flex items-center gap-2">
        <span
          className={cn(
            'h-2 w-2 rounded-full',
            connected ? 'bg-emerald-400' : 'bg-amber-400',
          )}
          aria-hidden="true"
        />
        {connected
          ? t('icpc.results.console.connected')
          : t('icpc.results.console.waiting')}
      </span>
      <button
        type="button"
        onClick={onReopen}
        className="rounded-md px-2.5 py-1 text-sm font-medium text-sky-300 hover:bg-white/10"
      >
        {connected
          ? t('icpc.results.console.focus')
          : t('icpc.results.console.reopen')}
      </button>
    </div>
  );
}

interface Upcoming {
  index: number;
  text: string;
  tone: 'solved' | 'failed' | 'neutral' | 'award';
}

/**
 * The next presses, in words and with their results: only the presenter
 * sees these, so they can announce a result as it lands.
 */
function Lookahead({
  data,
  beats,
  medals,
  beat,
}: {
  data: ResolverResponse;
  beats: Beat[];
  medals: Medals;
  beat: number;
}) {
  const { t } = useTranslation();
  // A board of its own, a few steps ahead of the audience's.
  const board = useMemo(() => createBoard(data), [data]);
  const items: Upcoming[] = [];
  for (
    let i = beat + 1;
    i < Math.min(beats.length, beat + 1 + LOOKAHEAD);
    i++
  ) {
    const item = beats[i];
    const step = data.steps[item.step];
    const name = data.teams[step.team].display_name;
    if (item.kind === 'arm' && step.kind === 'reveal') {
      items.push({
        index: i,
        text: t('icpc.results.beat.arm', {
          team: name,
          label: data.problem_labels[step.problem],
        }),
        tone: 'neutral',
      });
    } else if (item.kind === 'resolve' && step.kind === 'reveal') {
      seek(board, data.steps, appliedAt(beats, i, data.steps.length));
      const rank = displayRanks(board)[step.to];
      const label = data.problem_labels[step.problem];
      const solved = step.cell?.solved ?? false;
      items.push({
        index: i,
        text: !solved
          ? t('icpc.results.beat.fail', { team: name, label })
          : step.to < step.from
            ? t('icpc.results.beat.climb', { team: name, label, rank })
            : t('icpc.results.beat.solve', { team: name, label }),
        tone: solved ? 'solved' : 'failed',
      });
    } else if (item.kind === 'finalize' && step.kind === 'finalize') {
      items.push({
        index: i,
        text: t('icpc.results.beat.finalize', { team: name, rank: step.rank }),
        tone: 'neutral',
      });
    } else if (step.kind === 'finalize') {
      const medal = medalFor(step.rank, medals);
      const award =
        step.rank === 1
          ? t('icpc.results.award.champion')
          : medal
            ? t(`icpc.results.award.${medal}`)
            : t('icpc.results.award.firstSolve');
      items.push({
        index: i,
        text: t('icpc.results.beat.award', { team: name, award }),
        tone: 'award',
      });
    }
  }
  const [first, ...rest] = items;
  return (
    <aside className="flex min-h-0 flex-col gap-4 overflow-y-auto">
      <section className="rounded-xl bg-white/[0.04] p-4 ring-1 ring-white/10">
        <h2 className="text-xs font-semibold uppercase tracking-[0.2em] text-white/50">
          {t('icpc.results.console.next')}
        </h2>
        <p
          className={cn(
            'mt-2 text-xl font-semibold leading-snug',
            first && TONE[first.tone],
          )}
        >
          {first ? first.text : t('icpc.results.console.end')}
        </p>
      </section>
      {rest.length > 0 && (
        <section>
          <h2 className="mb-2 text-xs font-semibold uppercase tracking-[0.2em] text-white/50">
            {t('icpc.results.console.then')}
          </h2>
          <ol className="space-y-1.5 text-sm">
            {rest.map((item) => (
              <li
                key={item.index}
                className={cn('leading-snug', TONE[item.tone])}
              >
                {item.text}
              </li>
            ))}
          </ol>
        </section>
      )}
    </aside>
  );
}

const TONE: Record<Upcoming['tone'], string> = {
  solved: 'text-emerald-300',
  failed: 'text-red-300',
  neutral: 'text-white/85',
  award: 'text-amber-200',
};
