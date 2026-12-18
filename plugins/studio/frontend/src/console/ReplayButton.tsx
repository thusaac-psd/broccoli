import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { Rewind } from 'lucide-react';

import type { BoardFeed, ReplayOffer, Shot } from '../feed/types.ts';
import { readyInMs } from '../replay/clip.ts';
import { useReasonText } from '../suggestions/SuggestionList.tsx';

/** The shot that replays `offer`. */
export function replayShot(offer: ReplayOffer): Shot {
  return {
    scene: 'replay',
    params: { team: offer.team, verdict_at_ms: offer.verdict_at_ms },
  };
}

/**
 * The replay the server offers: the last high story that went on air, for
 * two minutes after its verdict. Pressing it (or R) readies the replay;
 * Take puts it on air, and it may be taken before its end is recorded, as
 * the overlay waits. Nothing shows while none is offered.
 */
export function ReplayButton({
  offer,
  board,
  now,
  onAir,
  onReady,
}: {
  offer: ReplayOffer | null | undefined;
  board: BoardFeed | null;
  /** Server time, epoch milliseconds. */
  now: number;
  /** This replay is on air. */
  onAir: boolean;
  onReady: (shot: Shot) => void;
}) {
  const { t } = useTranslation();
  const why = useReasonText(board);
  if (!offer || now > offer.until_ms) return null;
  const wait = readyInMs(offer.verdict_at_ms, now);
  const state = onAir
    ? t('studio.console.replay.onAir')
    : wait > 0
      ? t('studio.console.replay.readyIn', {
          seconds: Math.ceil(wait / 1000),
        })
      : t('studio.console.replay.ready');
  return (
    <Button
      type="button"
      variant="outline"
      className="h-auto min-w-0 justify-start gap-2 py-1.5 text-left"
      onClick={() => onReady(replayShot(offer))}
      title={t('studio.console.replay.hint')}
      data-testid="replay-offer"
    >
      <Rewind className="shrink-0" />
      <span className="flex min-w-0 flex-col">
        <span className="font-medium">{t('studio.console.replay.label')}</span>
        <span className="truncate text-xs font-normal text-muted-foreground">
          {why(offer.why)}
        </span>
      </span>
      <span
        className="ml-auto shrink-0 text-xs font-normal text-muted-foreground tabular-nums"
        data-testid="replay-offer-state"
      >
        {state}
      </span>
      <kbd className="shrink-0 rounded border px-1 font-mono text-xs font-normal text-muted-foreground">
        {t('studio.console.keys.replay')}
      </kbd>
    </Button>
  );
}
