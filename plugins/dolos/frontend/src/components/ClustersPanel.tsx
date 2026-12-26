import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  EmptyState,
  FilterDropdown,
  PaginatedList,
  QueryView,
  ShowMoreButton,
  useShowMore,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ListChecks, Network, Users } from 'lucide-react';

import { keys, useSimilarityApi } from '../api';
import { percent, personName } from '../lib/format';
import type { Cluster, Overview } from '../types';

/** Groups on one page. */
const GROUPS_PER_PAGE = 15;
/** Members shown on a group's card before it is expanded. */
const MEMBERS_SHOWN = 6;

/**
 * Groups of contestants linked by flagged pairs: three people sharing one
 * solution show as one group, not three pairs.
 */
export function ClustersPanel({
  contestId,
  overview,
  problemId,
  onProblemChange,
  onReview,
}: {
  contestId: number;
  overview: Overview;
  problemId?: number;
  onProblemChange: (problemId?: number) => void;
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
    <div className="space-y-3">
      <FilterDropdown
        icon={<ListChecks className="h-4 w-4" />}
        value={problemId == null ? 'all' : String(problemId)}
        options={[
          { value: 'all', label: t('dolos.filter.allProblems') },
          ...overview.problems.map((p) => ({
            value: String(p.problem_id),
            label: `${p.label} · ${p.title}`,
          })),
        ]}
        onChange={(v) => onProblemChange(v === 'all' ? undefined : Number(v))}
        className="w-auto max-w-72"
      />
      <QueryView
        query={query}
        failure={t('dolos.clusters.loadFailed')}
        isEmpty={(clusters) => clusters.length === 0}
        empty={
          <EmptyState
            icon={<Network className="h-8 w-8 text-muted-foreground" />}
          >
            {overview.flag_per_problem
              ? t('dolos.clusters.emptyOwn')
              : t('dolos.clusters.empty', { percent: overview.flag_threshold })}
          </EmptyState>
        }
      >
        {(clusters) => (
          <div className="space-y-3">
            <PaginatedList items={clusters} pageSize={GROUPS_PER_PAGE}>
              {(page) => (
                <ul className="divide-y rounded-lg border">
                  {page.map((cluster) => (
                    <li
                      key={`${cluster.problem_id}-${cluster.members[0]?.user_id}`}
                      className="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-2.5"
                    >
                      <span className="flex w-40 shrink-0 items-center gap-2">
                        <span className="inline-flex h-6 min-w-6 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold">
                          {cluster.label ?? '?'}
                        </span>
                        <span className="truncate text-sm font-medium">
                          {cluster.title}
                        </span>
                      </span>
                      <span className="inline-flex w-28 shrink-0 items-center gap-1 text-xs text-muted-foreground">
                        <Users className="h-3.5 w-3.5" />
                        {t('dolos.clusters.size', {
                          count: cluster.members.length,
                        })}
                      </span>
                      <Members
                        cluster={cluster}
                        onPick={(userId) => onReview(cluster, userId)}
                      />
                      <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
                        {t('dolos.clusters.stats', {
                          max: percent(cluster.max_similarity),
                          mean: percent(cluster.mean_similarity),
                          pairs: cluster.pair_ids.length,
                        })}
                      </span>
                      <Button
                        variant="outline"
                        size="sm"
                        className="h-7 shrink-0 text-xs"
                        onClick={() => onReview(cluster)}
                      >
                        {t('dolos.clusters.review')}
                      </Button>
                    </li>
                  ))}
                </ul>
              )}
            </PaginatedList>
          </div>
        )}
      </QueryView>
    </div>
  );
}

/** A group's members, collapsed to the first few when it is large. */
function Members({
  cluster,
  onPick,
}: {
  cluster: Cluster;
  onPick: (userId: number) => void;
}) {
  const { t } = useTranslation();
  const members = useShowMore(cluster.members, MEMBERS_SHOWN);
  return (
    <div className="flex min-w-0 grow basis-64 flex-wrap gap-1 max-h-40 overflow-y-auto">
      {members.shown.map((member) => (
        <button
          type="button"
          key={member.user_id}
          onClick={() => onPick(member.user_id)}
          className="rounded-full border bg-muted/50 px-2 py-px text-xs hover:border-primary hover:text-primary"
          title={t('dolos.clusters.memberPairs')}
        >
          {personName(member.username, member.display_name)}
        </button>
      ))}
      <ShowMoreButton state={members} />
    </div>
  );
}
