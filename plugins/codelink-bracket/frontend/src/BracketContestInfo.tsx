import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Badge } from '@broccoli/web-sdk/ui';
import { useState } from 'react';

import { useBracket } from './hooks/useBracket';
import { useMyMatch } from './hooks/useMyMatch';
import { playerLabel } from './lib/player';
import { firstOpponent } from './lib/stage';
import { MatchSheet } from './MatchSheet';
import { MyMatchPanel } from './MyMatchPanel';
import { NextStage } from './NextStage';
import { StageSchedule } from './StageSchedule';

/** Product name shown on the rules card; a brand, so it is not translated. */
const BRAND_NAME = 'Codelink';

/**
 * The contest homepage for the afternoon round. Contestants land here, so it
 * leads with their own match (rank the opponent's problems, then the
 * current problem and clock), or before the first stage whom they meet in
 * it, followed by the stage schedule and the rules card. The rules are fixed
 * by the format, so they need no per-contest configuration.
 */
export function BracketContestInfo({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const mine = useMyMatch(contestId);
  const { data: bracket } = useBracket(contestId, { enabled: !!user });
  const [openMatch, setOpenMatch] = useState<number | null>(null);
  if (!contestId) return null;
  const opponent =
    mine || !bracket ? null : firstOpponent(bracket.seeds, user?.id);
  return (
    <div className="mb-4 space-y-4">
      {mine && bracket && (
        <MyMatchPanel
          contestId={contestId}
          match={mine.match}
          side={mine.side}
          stages={bracket.stages}
          onOpenDetails={() => setOpenMatch(mine.match.id)}
        />
      )}
      {bracket && opponent && (
        <section className="space-y-1 rounded-xl border border-primary/30 bg-card px-5 py-4">
          <p className="text-sm">
            <span className="font-semibold">
              {t('codelink-bracket.my.firstMatch')}
            </span>
            {' · '}
            {t('codelink-bracket.my.vs', {
              name: playerLabel(opponent.name, opponent.user_id),
            })}
          </p>
          <NextStage stage={bracket.stages[0]} />
        </section>
      )}
      {bracket && bracket.stages.length > 0 && (
        <StageSchedule
          stages={bracket.stages}
          thirdPlace={bracket.third_place_enabled}
          defaultOpen
        />
      )}
      <section className="rounded-lg border border-border bg-card p-4 text-left">
        <div className="mb-2 flex items-center gap-2">
          <Badge>{BRAND_NAME}</Badge>
          <h2 className="font-semibold">{t('codelink-bracket.rules.title')}</h2>
        </div>
        <p className="text-sm text-muted-foreground">
          {t('codelink-bracket.rules.description')}
        </p>
        <p className="mt-2 text-sm text-muted-foreground">
          {t('codelink-bracket.rules.schedule')}
        </p>
        <p className="mt-2 text-sm text-muted-foreground">
          {t('codelink-bracket.rules.order')}
        </p>
      </section>
      <MatchSheet
        contestId={contestId}
        matchId={openMatch}
        onClose={() => setOpenMatch(null)}
      />
    </div>
  );
}
