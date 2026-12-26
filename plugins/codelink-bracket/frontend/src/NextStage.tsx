import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Timestamp } from '@broccoli/web-sdk/ui';

import { useStartsIn } from './parts';
import type { StageView } from './types';

/**
 * When the stage a player waits for starts, from the bracket's schedule:
 * a countdown and the time, or that staff have yet to set one.
 */
export function NextStage({ stage }: { stage: StageView | undefined }) {
  const { t } = useTranslation();
  const startsIn = useStartsIn(stage?.start_at_ms ?? null);
  if (!stage) return null;
  return (
    <p className="text-sm text-muted-foreground">
      {stage.phase === 'awaiting_reschedule' ? (
        t('codelink-bracket.next.reschedule')
      ) : stage.start_at_ms === null || startsIn === null ? (
        t('codelink-bracket.next.unscheduled')
      ) : startsIn === 'now' ? (
        t('codelink-bracket.card.starting')
      ) : (
        <>
          {t('codelink-bracket.next.startsIn', { time: startsIn })}
          {' · '}
          <Timestamp value={stage.start_at_ms} />
        </>
      )}
    </p>
  );
}
