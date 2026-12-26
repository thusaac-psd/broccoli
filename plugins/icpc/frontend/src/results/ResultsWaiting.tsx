import { useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useContestSlotContext } from '@broccoli/web-sdk/slot';
import { AttentionItem } from '@broccoli/web-sdk/ui';
import { Presentation } from 'lucide-react';
import { Link } from 'react-router';

import { useIcpcApi } from '../hooks/useIcpcApi';
import type { StandingsResponse } from '../types';
import { presentationPath } from './links';

/** How often the overview asks again while the stream is down. */
const POLL_MS = 60_000;

/** The board is asked only whether it waits for its reveal. */
const ONE_ROW = { page: 1, per_page: 1 };

/**
 * An ended contest whose board stays frozen for contestants, among what
 * needs attention: nobody sees the final results until an organizer
 * presents or reveals them.
 */
export function ResultsWaiting({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const api = useIcpcApi();
  const ended = useContestSlotContext()?.contest?.phase === 'ended';
  const { data } = useLiveQuery<StandingsResponse>({
    queryKey: ['icpc-standings', contestId, ONE_ROW],
    enabled: contestId !== undefined && ended,
    queryFn: () => api.getStandings(contestId!, ONE_ROW),
    pace: (board) => (board?.can_reveal ? POLL_MS : false),
    live: {
      channel: contestChannel(contestId),
      topics: 'icpc.board',
      invalidates: ['icpc-standings', contestId],
    },
  });
  if (contestId === undefined || !ended || !data?.can_reveal) return null;
  return (
    <AttentionItem
      icon={Presentation}
      label={t('icpc.results.waiting')}
      detail={t('icpc.results.waitingDetail')}
    >
      <Link to={presentationPath(contestId)} />
    </AttentionItem>
  );
}
