import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, EmptyState, QueryView } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { Network, Users } from 'lucide-react';

import { keys, useSimilarityApi } from '../api';
import { percent, personName } from '../lib/format';
import type { Cluster, Overview } from '../types';

/**
 * Groups of contestants linked by flagged pairs: three people sharing one
 * solution show as one group, not three pairs.
 */
export function ClustersPanel({
  contestId,
  overview,
  problemId,
  onReview,
}: {
  contestId: number;
  overview: Overview;
  problemId?: number;
  /** Show the pairs of one group's problem involving one of its members. */
  onReview: (cluster: Cluster, userId?: number) => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const query = useQuery({
    queryKey: keys.clusters(contestId, problemId),
    queryFn: () => api.clusters(problemId),
  });
  return (
    <QueryView
      query={query}
      failure={t('dolos.clusters.loadFailed')}
      isEmpty={(clusters) => clusters.length === 0}
      empty={
        <EmptyState
          icon={<Network className="h-8 w-8 text-muted-foreground" />}
        >
          {t('dolos.clusters.empty', { percent: overview.flag_threshold })}
        </EmptyState>
      }
    >
      {(clusters) => (
        <div className="space-y-3">
          <p className="text-xs text-muted-foreground">
            {t('dolos.clusters.explain', { percent: overview.flag_threshold })}
          </p>
          <ul className="grid gap-3 md:grid-cols-2">
            {clusters.map((cluster) => (
              <li
                key={`${cluster.problem_id}-${cluster.members[0]?.user_id}`}
                className="space-y-3 rounded-lg border p-4"
              >
                <div className="flex items-center gap-2">
                  <span className="inline-flex h-6 min-w-6 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold">
                    {cluster.label ?? '?'}
                  </span>
                  <span className="truncate text-sm font-medium">
                    {cluster.title}
                  </span>
                  <span className="ml-auto inline-flex items-center gap-1 text-xs text-muted-foreground">
                    <Users className="h-3.5 w-3.5" />
                    {t('dolos.clusters.size', {
                      count: cluster.members.length,
                    })}
                  </span>
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {cluster.members.map((member) => (
                    <button
                      type="button"
                      key={member.user_id}
                      onClick={() => onReview(cluster, member.user_id)}
                      className="rounded-full border bg-muted/50 px-2.5 py-0.5 text-xs hover:border-primary hover:text-primary"
                      title={t('dolos.clusters.memberPairs')}
                    >
                      {personName(member.username, member.display_name)}
                    </button>
                  ))}
                </div>
                <div className="flex items-center gap-3 text-xs text-muted-foreground">
                  <span>
                    {t('dolos.clusters.stats', {
                      max: percent(cluster.max_similarity),
                      mean: percent(cluster.mean_similarity),
                      pairs: cluster.pair_ids.length,
                    })}
                  </span>
                  <Button
                    variant="outline"
                    size="sm"
                    className="ml-auto h-7 text-xs"
                    onClick={() => onReview(cluster)}
                  >
                    {t('dolos.clusters.review')}
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        </div>
      )}
    </QueryView>
  );
}
