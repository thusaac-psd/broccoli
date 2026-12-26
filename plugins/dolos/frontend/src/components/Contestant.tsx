import {
  DisqualifyButton,
  useParticipantDisqualification,
} from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Badge } from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';

import { keys } from '../api';

/** Marks a contestant who is disqualified from the contest. */
export function DqMark({ on }: { on: boolean }) {
  const { t } = useTranslation();
  if (!on) return null;
  return (
    <Badge
      variant="destructive"
      className="shrink-0 px-1.5"
      title={t('dolos.disqualified')}
    >
      <span aria-hidden>{t('contest.disqualification.short')}</span>
      <span className="sr-only">{t('dolos.disqualified')}</span>
    </Badge>
  );
}

/**
 * What a confirmed finding can lead to: disqualifying each contestant it is
 * about, with the finding as the reason to start from.
 */
export function Consequences({
  contestId,
  contestants,
  reason,
}: {
  contestId: number;
  contestants: { userId: number; name: string; disqualified: boolean }[];
  reason: string;
}) {
  return (
    <div className="flex flex-wrap items-center gap-x-5 gap-y-2 rounded-md border bg-muted/40 px-3 py-2">
      {contestants.map((contestant) => (
        <Consequence
          key={contestant.userId}
          contestId={contestId}
          reason={reason}
          {...contestant}
        />
      ))}
    </div>
  );
}

function Consequence({
  contestId,
  userId,
  name,
  disqualified,
  reason,
}: {
  contestId: number;
  userId: number;
  name: string;
  disqualified: boolean;
  reason: string;
}) {
  const queryClient = useQueryClient();
  const status = useParticipantDisqualification(contestId, userId);
  const now = status.data && status.data.disqualification != null;
  // The lists carry the mark too: read them again once it moves.
  useEffect(() => {
    if (now !== undefined && now !== disqualified) {
      void queryClient.invalidateQueries({ queryKey: keys.all(contestId) });
    }
  }, [contestId, disqualified, now, queryClient]);
  return (
    <span className="inline-flex items-center gap-2 text-sm">
      <span className="max-w-60 truncate font-medium" title={name}>
        {name}
      </span>
      <DisqualifyButton
        contestId={contestId}
        userId={userId}
        name={name}
        defaultReason={reason}
      />
    </span>
  );
}
