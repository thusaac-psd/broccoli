import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn, randomUuid } from '@broccoli/web-sdk/utils';
import { useCallback, useEffect, useRef, useState } from 'react';

import {
  AUDIENCE_COMMANDS,
  type Command,
  showChannel,
  type ShowSetup,
  type ShowState,
  type ToAudience,
  type ToPresenter,
} from './show';
import {
  StageView,
  toggleFullscreen,
  useCommandKeys,
  useIdle,
  useLeaveFullscreenOnExit,
} from './Stage';

/**
 * The audience screen: the board alone, for the projector, driven from the
 * presenter's window. It shows no controls; a clicker aimed at it still
 * works, since it passes its presses on. If the presenter's window closes,
 * it keeps the last board shown rather than going blank on stage.
 */
export function AudienceScreen({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const [show, setShow] = useState<{
    setup: ShowSetup;
    state: ShowState;
  } | null>(null);
  const [fullscreen, setFullscreen] = useState(false);
  const idle = useIdle(1500);
  const channel = useRef<BroadcastChannel | null>(null);
  // This screen, and the presenter it follows: the newest one to open.
  const [self] = useState(() => randomUuid());
  const presenter = useRef<{ id: string; started: number } | null>(null);

  useEffect(() => {
    const bc = showChannel(contestId);
    if (!bc) return;
    channel.current = bc;
    const send = (message: ToPresenter) => bc.postMessage(message);
    const size = () => ({
      from: self,
      width: window.innerWidth,
      height: window.innerHeight,
    });
    bc.onmessage = (event: MessageEvent<ToAudience>) => {
      const message = event.data;
      const followed = presenter.current;
      switch (message.type) {
        case 'setup':
          if (followed && message.started < followed.started) break;
          presenter.current = { id: message.from, started: message.started };
          setShow({ setup: message.setup, state: message.state });
          break;
        case 'state':
          if (message.from !== followed?.id) break;
          setShow((now) => now && { ...now, state: message.state });
          break;
        case 'bye':
          // The board stays up; another presenter still open takes over.
          if (message.from !== followed?.id) break;
          presenter.current = null;
          send({ type: 'hello', ...size() });
          break;
        default:
          message satisfies never;
      }
    };
    send({ type: 'hello', ...size() });
    const onResize = () => send({ type: 'size', ...size() });
    const onLeave = () => send({ type: 'bye', from: self });
    window.addEventListener('resize', onResize);
    window.addEventListener('pagehide', onLeave);
    return () => {
      onLeave();
      window.removeEventListener('resize', onResize);
      window.removeEventListener('pagehide', onLeave);
      bc.close();
      channel.current = null;
    };
  }, [contestId, self]);

  useEffect(() => {
    const sync = () => setFullscreen(document.fullscreenElement !== null);
    document.addEventListener('fullscreenchange', sync);
    return () => document.removeEventListener('fullscreenchange', sync);
  }, []);
  useLeaveFullscreenOnExit();

  const onKey = useCallback(
    (command: Command | null) => {
      const to = presenter.current?.id;
      if (command === 'fullscreen') toggleFullscreen();
      else if (to && command && AUDIENCE_COMMANDS.includes(command)) {
        channel.current?.postMessage({
          type: 'command',
          from: self,
          to,
          command,
        } satisfies ToPresenter);
      }
    },
    [self],
  );
  useCommandKeys(onKey, true);

  return (
    <div
      className={cn(
        'fixed inset-0 z-40 bg-[#0b0d12] text-white',
        idle && 'cursor-none',
      )}
      role="application"
      aria-label={t('icpc.results.stage.label')}
      aria-roledescription={t('icpc.results.stage.roleDescription')}
      onDoubleClick={toggleFullscreen}
    >
      {show ? (
        <StageView
          data={show.setup.data}
          beats={show.setup.beats}
          medals={show.setup.medals}
          title={show.setup.title}
          state={show.state}
        />
      ) : (
        <div className="flex h-full items-center justify-center text-lg text-white/60">
          {t('icpc.results.audience.waiting')}
        </div>
      )}
      {!fullscreen && (
        <button
          type="button"
          onClick={toggleFullscreen}
          className={cn(
            'absolute right-4 top-4 z-20 rounded-md bg-zinc-900/90 px-3 py-1.5 text-sm text-white/80 ring-1 ring-white/15 transition-opacity hover:bg-zinc-800',
            idle && 'pointer-events-none opacity-0',
          )}
        >
          {t('icpc.results.audience.fullscreen')}
        </button>
      )}
    </div>
  );
}
