import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { AttentionItem, QueryErrorState } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ScanSearch } from 'lucide-react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from './api';
import { similarityPath } from './lib/links';
import type { Overview } from './types';

/** The findings to review, among what needs attention in the contest. */
export function SimilarityToReview({ contestId }: { contestId?: number }) {
  return contestId === undefined ? null : <ToReview contestId={contestId} />;
}

function ToReview({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const state = useQueryState<Overview>(
    useQuery<Overview>({
      queryKey: keys.overview(contestId),
      queryFn: () => api.overview(),
    }),
  );
  if (state.status === 'error') {
    return (
      <li className="px-3 py-2.5">
        <QueryErrorState state={state} failure={t('dolos.page.loadFailed')} />
      </li>
    );
  }
  const overview = loadedData(state);
  if (!overview) return null;
  const { problems } = overview;
  const pairs = problems.reduce((n, p) => n + p.flagged_unreviewed, 0);
  const matches = problems.reduce(
    (n, p) => n + p.reference_flagged_unreviewed,
    0,
  );
  return (
    <>
      {pairs > 0 && (
        <AttentionItem
          icon={ScanSearch}
          label={t('dolos.attention.pairs', { count: pairs })}
        >
          <Link to={similarityPath(contestId)} />
        </AttentionItem>
      )}
      {matches > 0 && (
        <AttentionItem
          icon={ScanSearch}
          label={t('dolos.attention.matches', { count: matches })}
        >
          <Link to={similarityPath(contestId, { tab: 'matches' })} />
        </AttentionItem>
      )}
    </>
  );
}
