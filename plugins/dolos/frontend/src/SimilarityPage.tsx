import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  PageLayout,
  QueryView,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import { Link, useLocation, useMatch, useSearchParams } from 'react-router';

import { keys, useSimilarityApi } from './api';
import { AnalysisPanel } from './components/AnalysisPanel';
import { ClustersPanel } from './components/ClustersPanel';
import { HabitsTable } from './components/HabitsTable';
import { PairsTable } from './components/PairsTable';
import {
  CheckBar,
  ProblemsList,
  useStartRuns,
} from './components/ProblemsPanel';
import { ReferenceMatchesTable } from './components/ReferenceMatches';
import { ReferencesPanel } from './components/ReferencesPanel';
import { comparingReferences } from './lib/format';
import { SIMILARITY_ROUTE } from './lib/links';
import type {
  HabitFilters,
  MatchFilters,
  Overview,
  PairFilters,
} from './types';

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
  const location = useLocation();
  const api = useSimilarityApi(contestId);
  const query = useLiveQuery<Overview>({
    queryKey: keys.overview(contestId),
    queryFn: () => api.overview(),
    pace: (data) =>
      data?.problems.some((p) => p.pending || comparingReferences(p))
        ? RUNNING_POLL_MS
        : false,
    // Only staff watch it, and only while a comparison runs.
    live: {
      pollOnly: 'a comparison advances in timer steps, which no event tells',
    },
  });

  // Each problem publishes pairs and matches independently. Refresh the
  // visible data even if another problem is still being compared.
  const queryClient = useQueryClient();
  const published = query.data?.problems
    .map(
      (p) =>
        `${p.problem_id}/${p.run_id}/${p.run_status}/${p.reference_pass_id}`,
    )
    .join(',');
  const previous = useRef(published);
  useEffect(() => {
    if (
      previous.current != null &&
      published != null &&
      previous.current !== published
    ) {
      void queryClient.invalidateQueries({ queryKey: keys.all(contestId) });
    }
    previous.current = published;
  }, [contestId, published, queryClient]);

  return (
    <PageLayout
      pageId="dolos-similarity"
      back={{
        label: t('dolos.page.back'),
        link: <Link to={`/contests/${contestId}`} />,
      }}
      title={t('dolos.page.title')}
      subtitle={t('dolos.page.flagsOnly')}
    >
      <QueryView query={query} failure={t('dolos.page.loadFailed')}>
        {(overview) => (
          <Loaded
            key={String(contestId) + location.search}
            contestId={contestId}
            overview={overview}
          />
        )}
      </QueryView>
    </PageLayout>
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
  const [tab, setTab] = useState(() => {
    const requested = searchParams.get('tab');
    if (
      requested &&
      ['history', 'common', 'matches', 'habits', 'references'].includes(
        requested,
      )
    )
      return requested;
    return overview.problems.some((p) => p.has_results) ? 'pairs' : 'problems';
  });
  const [filters, setFilters] = useState<PairFilters>(() => {
    const problemId = idParam('problem');
    const userId = idParam('user');
    // Opened on a contestant: every pair of theirs, not just the flagged.
    return userId != null
      ? { problemId, userId }
      : {
          flagged: true,
          review: 'unreviewed',
          problemId,
        };
  });

  const [matchFilters, setMatchFilters] = useState<MatchFilters>(() => ({
    ...(idParam('user') != null
      ? { userId: idParam('user') }
      : {
          minSimilarity: overview.reference_flag_threshold,
          review: 'unreviewed' as const,
        }),
    problemId: idParam('problem'),
  }));
  const [habitFilters, setHabitFilters] = useState<HabitFilters>(() => ({
    problemId: idParam('problem'),
    ...(idParam('user') != null
      ? { userId: idParam('user') }
      : { review: 'unreviewed' as const }),
  }));
  const [groupProblem, setGroupProblem] = useState(() => idParam('problem'));
  const api = useSimilarityApi(contestId);
  const habitsToReview = useQuery({
    queryKey: keys.habitsToReview(contestId),
    queryFn: () =>
      api.habits({}, { page: 1, per_page: 1 }).then((r) => r.to_review),
  });
  const aiToReview = overview.problems.reduce(
    (n, p) => n + p.reference_flagged_unreviewed,
    0,
  );

  return (
    <div className="space-y-3">
      <CheckBar overview={overview} runs={runs} />
      <Tabs value={tab} onValueChange={setTab}>
        <TabsList>
          <TabsTrigger value="pairs">{t('dolos.tab.pairs')}</TabsTrigger>
          <TabsTrigger value="history">{t('dolos.tab.history')}</TabsTrigger>
          <TabsTrigger value="common">{t('dolos.tab.common')}</TabsTrigger>
          <TabsTrigger value="matches" className="gap-1.5">
            {t('dolos.tab.matches')}
            {aiToReview > 0 && (
              <span className="rounded-full bg-amber-500/15 px-1.5 text-xs font-medium tabular-nums text-amber-800 dark:text-amber-300">
                {aiToReview}
              </span>
            )}
          </TabsTrigger>
          <TabsTrigger value="habits" className="gap-1.5">
            {t('dolos.tab.habits')}
            {habitsToReview.data !== undefined && habitsToReview.data > 0 && (
              <span className="rounded-full bg-amber-500/15 px-1.5 text-xs font-medium tabular-nums text-amber-800 dark:text-amber-300">
                {habitsToReview.data}
              </span>
            )}
          </TabsTrigger>
          <TabsTrigger value="clusters">{t('dolos.tab.clusters')}</TabsTrigger>
          <TabsTrigger value="problems">{t('dolos.tab.problems')}</TabsTrigger>
          <TabsTrigger value="references">
            {t('dolos.tab.references')}
          </TabsTrigger>
        </TabsList>
        <TabsContent value="pairs" forceMount className={KEEP_MOUNTED}>
          <PairsTable
            contestId={contestId}
            overview={overview}
            filters={filters}
            onFiltersChange={setFilters}
          />
        </TabsContent>
        <TabsContent value="history" forceMount className={KEEP_MOUNTED}>
          <AnalysisPanel
            contestId={contestId}
            view="history"
            overview={overview}
            initialUser={idParam('user')}
            initialProblem={idParam('problem')}
            active={tab === 'history'}
          />
        </TabsContent>
        <TabsContent value="common" forceMount className={KEEP_MOUNTED}>
          <AnalysisPanel
            contestId={contestId}
            view="common"
            overview={overview}
            initialProblem={idParam('problem')}
            active={tab === 'common'}
          />
        </TabsContent>
        <TabsContent value="matches" forceMount className={KEEP_MOUNTED}>
          <ReferenceMatchesTable
            contestId={contestId}
            overview={overview}
            filters={matchFilters}
            onFiltersChange={setMatchFilters}
          />
        </TabsContent>
        <TabsContent value="habits" forceMount className={KEEP_MOUNTED}>
          <HabitsTable
            contestId={contestId}
            overview={overview}
            filters={habitFilters}
            onFiltersChange={setHabitFilters}
          />
        </TabsContent>
        <TabsContent value="clusters" forceMount className={KEEP_MOUNTED}>
          <ClustersPanel
            contestId={contestId}
            overview={overview}
            problemId={groupProblem}
            onProblemChange={setGroupProblem}
            onReview={(cluster, userId) => {
              setFilters({
                problemId: cluster.problem_id,
                userId,
                flagged: true,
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
        <TabsContent value="references" forceMount className={KEEP_MOUNTED}>
          <ReferencesPanel contestId={contestId} overview={overview} />
        </TabsContent>
      </Tabs>
    </div>
  );
}
