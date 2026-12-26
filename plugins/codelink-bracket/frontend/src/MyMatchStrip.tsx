import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ArrowRight, Swords } from 'lucide-react';
import { Link } from 'react-router';

import { problemPath } from './lib/links';
import { playerLabel } from './lib/player';
import { matchNameKey } from './lib/rounds';
import { gameLabel } from './lib/stage';
import { finishingPlace, playerStage, type Side } from './lib/stage';
import { useGameClock, useStartsIn } from './parts';
import type { MatchView } from './types';

/**
 * One line pointing a player back to their match: to the problem they play
 * now, else to the contest homepage, whose full panel (ranking, schedule)
 * says what comes next.
 */
export function MyMatchStrip({
  contestId,
  match,
  side,
}: {
  contestId: number;
  match: MatchView;
  side: Side;
}) {
  const { t } = useTranslation();
  const clock = useGameClock(match);
  const startsIn = useStartsIn(match.starts_at_ms);
  const stage = playerStage(match, side);
  const place = finishingPlace(match, side);
  const opponent =
    side === 'a'
      ? playerLabel(match.player_b_name, match.player_b)
      : playerLabel(match.player_a_name, match.player_a);
  const status = place
    ? t('codelink-bracket.my.placement', { place })
    : stage.kind === 'play'
      ? `${t(
          ...gameLabel(match, stage.game),
        )}${clock ? ` · ${clock.text}` : ''}`
      : stage.kind === 'waiting_start' && startsIn !== null
        ? startsIn === 'now'
          ? t('codelink-bracket.card.starting')
          : t('codelink-bracket.my.startsIn', { time: startsIn })
        : t(`codelink-bracket.strip.${stage.kind}`);
  const urgent = stage.kind === 'rank' || stage.kind === 'play';
  const problemId = stage.kind === 'play' ? stage.problemId : null;
  return (
    <div
      className={cn(
        'flex flex-wrap items-center gap-x-3 gap-y-2 rounded-xl border px-4 py-2.5 text-sm',
        urgent ? 'border-primary/40 bg-primary/5' : 'border-border bg-card',
      )}
    >
      <Swords className="h-4 w-4 text-primary" />
      <span className="font-medium">{t('codelink-bracket.my.title')}</span>
      <span className="text-muted-foreground">
        {t(matchNameKey(match))} ·{' '}
        {t('codelink-bracket.my.vs', { name: opponent })}
      </span>
      <span className={cn('font-medium', urgent && 'text-primary')}>
        {status}
      </span>
      <Button
        asChild
        size="sm"
        variant={urgent ? 'default' : 'outline'}
        className="ml-auto"
      >
        <Link
          to={
            problemId === null
              ? `/contests/${contestId}`
              : problemPath(contestId, problemId)
          }
        >
          {t(
            problemId === null
              ? 'codelink-bracket.strip.go'
              : 'codelink-bracket.my.solve',
          )}
          <ArrowRight className="ml-1.5 h-3.5 w-3.5" />
        </Link>
      </Button>
    </div>
  );
}
