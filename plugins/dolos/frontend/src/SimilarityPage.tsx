import { useAuth } from '@broccoli/web-sdk/auth';
import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  QueryView,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeft, ScanSearch, ShieldCheck } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Link, useMatch, useSearchParams } from 'react-router';

import { keys, useSimilarityApi } from './api';
import { ClustersPanel } from './components/ClustersPanel';
import { PairsTable } from './components/PairsTable';
import {
  CheckBar,
  ProblemsList,
  useStartRuns,
} from './components/ProblemsPanel';
import { SIMILARITY_ROUTE } from './lib/links';
import type { Overview, PairFilters } from './types';

/**
 * Tabs stay mounted while hidden, so a tab keeps its page, filters and
 * selection, and the compare view's previous and next, across switches.
 */
const KEEP_MOUNTED = 'data-[state=inactive]:hidden';

/** While a check runs, the page asks for news this often. */
const RUNNING_POLL_MS = 3_000;

/** A contest's similarity check: run it, then review what it flags. */
export function SimilarityPage() {
  const { t } = useTranslation();
  const { user } = useAuth();
  // The page renders under the app's catch-all route, which has no params
  // of its own; the plugin's route pattern reads the contest from the URL.
  const route = useMatch(SIMILARITY_ROUTE);
  const contestId = Number(route?.params.contestId);

  if (!user?.permissions.includes(CONTEST_MANAGE)) {
    return (
      <div className="flex h-[60vh] items-center justify-center p-6">
        <p className="text-sm text-muted-foreground">
          {t('dolos.page.staffOnly')}
        </p>
      </div>
    );
  }
  if (!Number.isInteger(contestId) || contestId <= 0) {
    return (
      <div className="flex h-[60vh] items-center justify-center p-6">
        <p className="text-sm text-muted-foreground">
          {t('dolos.page.badContest')}
        </p>
      </div>
    );
  }
  return <SimilarityContent contestId={contestId} />;
}

function SimilarityContent({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const query = useQuery({
    queryKey: keys.overview(contestId),
    queryFn: () => api.overview(),
    refetchInterval: pollInterval<Overview>((data) =>
      data?.problems.some((p) => p.pending) ? RUNNING_POLL_MS : false,
    ),
  });

  // A finished check replaces the contest's pairs: refresh every view.
  const queryClient = useQueryClient();
  const pending = query.data?.problems.some((p) => p.pending) === true;
  const wasPending = useRef(pending);
  useEffect(() => {
    if (wasPending.current && !pending) {
      void queryClient.invalidateQueries({ queryKey: keys.all(contestId) });
    }
    wasPending.current = pending;
  }, [contestId, pending, queryClient]);

  return (
    <div className="mx-auto w-full max-w-7xl space-y-4 p-6 max-sm:p-4">
      <Link
        to={`/contests/${contestId}`}
        className="inline-flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground"
      >
        <ArrowLeft className="h-3.5 w-3.5" />
        {t('dolos.page.back')}
      </Link>
      <header className="flex items-start gap-3">
        <ScanSearch className="mt-1 h-6 w-6 shrink-0 text-primary" />
        <div>
          <h1 className="text-2xl font-bold tracking-tight text-foreground">
            {t('dolos.page.title')}
          </h1>
          <p className="mt-1 inline-flex items-center gap-1.5 text-xs text-muted-foreground">
            <ShieldCheck className="h-3.5 w-3.5" />
            {t('dolos.page.flagsOnly')}
          </p>
        </div>
      </header>
      <QueryView query={query} failure={t('dolos.page.loadFailed')}>
        {(overview) => <Loaded contestId={contestId} overview={overview} />}
      </QueryView>
    </div>
  );
}

function Loaded({
  contestId,
  overview,
}: {
  contestId: number;
  overview: Overview;
}) {
  const { t } = useTranslation();
  const [searchParams] = useSearchParams();
  const idParam = (name: string) => {
    const id = Number(searchParams.get(name));
    return Number.isInteger(id) && id > 0 ? id : undefined;
  };
  const runs = useStartRuns(contestId);
  // Nothing to review before the first check: open where checks start.
  const [tab, setTab] = useState(() =>
    overview.problems.some((p) => p.has_results) ? 'pairs' : 'problems',
  );
  const [filters, setFilters] = useState<PairFilters>(() => {
    const problemId = idParam('problem');
    const userId = idParam('user');
    // Opened on a contestant: every pair of theirs, not just the flagged.
    return userId != null
      ? { problemId, userId }
      : {
          minSimilarity: overview.flag_threshold,
          review: 'unreviewed',
          problemId,
        };
  });

  return (
    <div className="space-y-3">
      <CheckBar overview={overview} runs={runs} />
      <Tabs value={tab} onValueChange={setTab} className="space-y-3">
        <TabsList>
          <TabsTrigger value="pairs">{t('dolos.tab.pairs')}</TabsTrigger>
          <TabsTrigger value="clusters">{t('dolos.tab.clusters')}</TabsTrigger>
          <TabsTrigger value="problems">{t('dolos.tab.problems')}</TabsTrigger>
        </TabsList>
        <TabsContent value="pairs" forceMount className={KEEP_MOUNTED}>
          <PairsTable
            contestId={contestId}
            overview={overview}
            filters={filters}
            onFiltersChange={setFilters}
          />
        </TabsContent>
        <TabsContent value="clusters" forceMount className={KEEP_MOUNTED}>
          <ClustersPanel
            contestId={contestId}
            overview={overview}
            problemId={filters.problemId}
            onReview={(cluster, userId) => {
              setFilters({
                problemId: cluster.problem_id,
                userId,
                minSimilarity: overview.flag_threshold,
              });
              setTab('pairs');
            }}
          />
        </TabsContent>
        <TabsContent value="problems" forceMount className={KEEP_MOUNTED}>
          <ProblemsList
            overview={overview}
            runs={runs}
            onPickProblem={(problemId) => {
              setFilters({ ...filters, problemId });
              setTab('pairs');
            }}
          />
        </TabsContent>
      </Tabs>
    </div>
  );
}
