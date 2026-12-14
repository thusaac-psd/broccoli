import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SUBMISSION_VIEW_ALL } from '@broccoli/web-sdk/permissions';
import {
  getStatusLabel,
  getVerdictFilterLabel,
  listPollPace,
  parseVerdictFilter,
  SUBMISSION_STATUS_FILTER_OPTIONS,
  type SubmissionStatusFilterValue,
  submissionViewKeys,
  toSubmissionStatus,
  toVerdictParam,
  VERDICT_FILTER_OPTIONS,
  type VerdictFilterValue,
} from '@broccoli/web-sdk/submission';
import {
  Button,
  FilterBar,
  FilterDropdown,
  Input,
  QueryView,
  SignInPrompt,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import {
  BookOpen,
  CircleCheck,
  Code2,
  ListFilter,
  Search,
  X,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router';

import { UserPicker } from '@/components/RecordPickers';
import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';
import { useSupportedLanguages } from '@/features/problem/hooks/use-supported-languages';
import {
  fetchAllPages,
  MAX_PER_PAGE,
} from '@/features/submission/api/fetch-all-pages';
import { fetchContestSubmissions } from '@/features/submission/api/fetch-contest-submissions';
import type { SubmissionListPage } from '@/features/submission/api/fetch-submissions';
import { useBulkRejudge } from '@/features/submission/hooks/use-bulk-rejudge';
import { useCompareSelection } from '@/features/submission/hooks/use-compare-selection';
import { useCursorPages } from '@/features/submission/hooks/use-cursor-pages';
import { filterOptions } from '@/features/submission/utils/filter-options';

import { BulkRejudgeBar, BulkRejudgeToggle } from './BulkRejudge';
import {
  CompareSelectionBar,
  CompareSelectionToggle,
} from './CompareSelection';
import { SubmissionListPager } from './SubmissionListPager';
import { SubmissionsTable } from './SubmissionsTable';

const PER_PAGE = 20;

function parsePositiveInt(value: string | null) {
  if (!value) return null;
  const parsed = Number(value);
  return Number.isInteger(parsed) && parsed > 0 ? parsed : null;
}

function parseStatus(value: string | null): SubmissionStatusFilterValue {
  return SUBMISSION_STATUS_FILTER_OPTIONS.includes(
    value as SubmissionStatusFilterValue,
  )
    ? (value as SubmissionStatusFilterValue)
    : 'all';
}

export function ContestSubmissions({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const [searchParams, setSearchParams] = useSearchParams();
  // Which rows a viewer sees (their own, or everyone's when the contest
  // shows submissions or they are staff) is the server's call; the cache is
  // per viewer because the rows are.
  const viewerKey = viewerCacheKey(user);

  // Staff pick anyone's submissions by user; everyone else narrows to their
  // own (`?user=` as a problem's recent submissions link it) or finds a
  // peer's by name in the search text.
  const canPickUser = !!user?.permissions.includes(SUBMISSION_VIEW_ALL);

  const pages = useCursorPages();
  const appliedQ = (searchParams.get('q') ?? '').trim();
  const appliedProblemId = parsePositiveInt(searchParams.get('problem'));
  const userParam = parsePositiveInt(searchParams.get('user'));
  const appliedUser = canPickUser
    ? userParam
    : !!user && userParam === user.id
      ? user.id
      : null;
  const onlyMine = !canPickUser && appliedUser !== null;
  const appliedLanguage = searchParams.get('language') ?? null;
  const appliedStatus = parseStatus(searchParams.get('status'));
  const appliedVerdict = parseVerdictFilter(searchParams.get('verdict'));

  const [draftQ, setDraftQ] = useState(appliedQ);
  const [draftUser, setDraftUser] = useState<number | null>(appliedUser);
  const [draftProblemId, setDraftProblemId] = useState<string>(
    appliedProblemId ? String(appliedProblemId) : 'all',
  );
  const [draftLanguage, setDraftLanguage] = useState<string>(
    appliedLanguage ?? 'all',
  );
  const [draftStatus, setDraftStatus] =
    useState<SubmissionStatusFilterValue>(appliedStatus);
  const [draftVerdict, setDraftVerdict] =
    useState<VerdictFilterValue>(appliedVerdict);

  useEffect(() => {
    setDraftQ(appliedQ);
    setDraftUser(appliedUser);
    setDraftProblemId(appliedProblemId ? String(appliedProblemId) : 'all');
    setDraftLanguage(appliedLanguage ?? 'all');
    setDraftStatus(appliedStatus);
    setDraftVerdict(appliedVerdict);
  }, [
    appliedLanguage,
    appliedProblemId,
    appliedQ,
    appliedStatus,
    appliedUser,
    appliedVerdict,
  ]);

  const updateSearchParams = useCallback(
    (
      updates: {
        q?: string | null;
        user?: number | null;
        problem?: number | null;
        language?: string | null;
        status?: SubmissionStatusFilterValue;
        verdict?: VerdictFilterValue;
      },
      options?: { replace?: boolean },
    ) => {
      const next = new URLSearchParams(searchParams);
      const nextQ = updates.q === undefined ? appliedQ : updates.q;
      const nextUser = updates.user === undefined ? appliedUser : updates.user;
      const nextProblem =
        updates.problem === undefined ? appliedProblemId : updates.problem;
      const nextLanguage =
        updates.language === undefined ? appliedLanguage : updates.language;
      const nextStatus = updates.status ?? appliedStatus;
      const nextVerdict = updates.verdict ?? appliedVerdict;

      // Any filter change starts the list over.
      next.delete('cursor');

      if (nextQ) next.set('q', nextQ);
      else next.delete('q');

      if (nextUser) next.set('user', String(nextUser));
      else next.delete('user');

      if (nextProblem) {
        next.set('problem', String(nextProblem));
      } else {
        next.delete('problem');
      }

      if (nextLanguage) {
        next.set('language', nextLanguage);
      } else {
        next.delete('language');
      }

      if (nextStatus !== 'all') {
        next.set('status', nextStatus);
      } else {
        next.delete('status');
      }

      if (nextVerdict !== 'all') {
        next.set('verdict', nextVerdict);
      } else {
        next.delete('verdict');
      }

      setSearchParams(next, { replace: options?.replace ?? false });
    },
    [
      appliedLanguage,
      appliedProblemId,
      appliedQ,
      appliedStatus,
      appliedUser,
      appliedVerdict,
      searchParams,
      setSearchParams,
    ],
  );

  // Filter options only; the list itself reports its own failure.
  const problems = useContestProblems(contestId);

  const languages = useSupportedLanguages();

  const filters = {
    contestId,
    problemId: appliedProblemId,
    userId: appliedUser,
    q: appliedQ || null,
    language: appliedLanguage,
    status: toSubmissionStatus(appliedStatus),
    verdict: toVerdictParam(appliedVerdict),
  };
  const submissionsQuery = useQuery({
    queryKey: submissionViewKeys.list(
      'contest',
      String(contestId),
      String(appliedProblemId ?? 'all'),
      String(appliedUser ?? 'all'),
      appliedQ,
      String(appliedLanguage ?? 'all'),
      appliedStatus,
      appliedVerdict,
      pages.cursor,
      viewerKey,
    ),
    enabled: !!user,
    queryFn: () =>
      fetchContestSubmissions(apiClient, {
        ...filters,
        cursor: pages.cursor,
        per_page: PER_PAGE,
        sort_by: 'created_at',
        sort_order: 'desc',
      }),
    // Rows still being judged move on their own: re-read the page until
    // every row it shows is settled.
    refetchInterval: pollInterval<SubmissionListPage>((page) =>
      listPollPace(page?.data),
    ),
  });

  const bulk = useBulkRejudge({
    listKey: submissionViewKeys.list('contest', String(contestId)),
    filterKey: ['contest', filters],
    fetchMatching: () =>
      fetchAllPages((cursor) =>
        fetchContestSubmissions(apiClient, {
          ...filters,
          cursor,
          per_page: MAX_PER_PAGE,
          sort_by: 'created_at',
          sort_order: 'desc',
        }),
      ),
  });

  const compare = useCompareSelection();

  const pagination = submissionsQuery.data?.pagination;

  const problemOptions = useMemo(
    () =>
      filterOptions(
        {
          all: t('submissions.filters.allProblems'),
          allUnavailable: t('submissions.filters.allProblemsUnavailable'),
        },
        problems.data?.map((p) => ({
          value: String(p.problem_id),
          label: `${p.label}. ${p.problem_title}`,
        })),
        problems.isError,
        appliedProblemId ? String(appliedProblemId) : null,
      ),
    [problems.data, problems.isError, appliedProblemId, t],
  );

  const languageOptions = useMemo(
    () =>
      filterOptions(
        {
          all: t('submissions.filters.allLanguages'),
          allUnavailable: t('submissions.filters.allLanguagesUnavailable'),
        },
        languages.data?.map((l) => ({ value: l.id, label: l.name })),
        languages.isError,
        appliedLanguage ?? null,
      ),
    [languages.data, languages.isError, appliedLanguage, t],
  );

  const statusOptions = useMemo(
    () =>
      SUBMISSION_STATUS_FILTER_OPTIONS.map((s) => ({
        value: s,
        label: getStatusLabel(s, t),
      })),
    [t],
  );

  const verdictOptions = useMemo(
    () =>
      VERDICT_FILTER_OPTIONS.map((v) => ({
        value: v,
        label: getVerdictFilterLabel(v, t),
      })),
    [t],
  );

  const applyFilters = () => {
    const nextProblemId =
      draftProblemId === 'all' ? null : Number(draftProblemId);
    updateSearchParams({
      q: draftQ.trim() || null,
      user: canPickUser ? draftUser : appliedUser,
      problem: nextProblemId,
      language: draftLanguage === 'all' ? null : draftLanguage,
      status: draftStatus,
      verdict: draftVerdict,
    });
  };

  return (
    <div className="flex flex-col gap-4">
      <FilterBar
        active={
          !!appliedQ ||
          appliedUser !== null ||
          appliedProblemId !== null ||
          appliedLanguage !== null ||
          appliedStatus !== 'all' ||
          appliedVerdict !== 'all'
        }
        onClear={() =>
          updateSearchParams({
            q: null,
            user: null,
            problem: null,
            language: null,
            status: 'all',
            verdict: 'all',
          })
        }
        search={
          <div className="relative">
            <Search className="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground" />
            <Input
              aria-label={t('submissions.filters.searchContestPlaceholder')}
              type="search"
              placeholder={t('submissions.filters.searchContestPlaceholder')}
              value={draftQ}
              onChange={(e) => setDraftQ(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') applyFilters();
              }}
              className="h-8 pl-8"
            />
          </div>
        }
        actions={
          <>
            <Button className="h-9 shrink-0" onClick={applyFilters}>
              <Search className="mr-1 h-4 w-4" />
              {t('submissions.filters.search')}
            </Button>
            {onlyMine && (
              <Button
                variant="secondary"
                className="h-9 shrink-0"
                onClick={() => updateSearchParams({ user: null })}
              >
                {t('submissions.filters.mine')}
                <X className="ml-1 h-4 w-4" aria-hidden />
              </Button>
            )}
            <CompareSelectionToggle
              compare={compare}
              onEnter={() => bulk.active && bulk.toggle()}
            />
            <BulkRejudgeToggle
              bulk={bulk}
              onEnter={() => compare.active && compare.toggle()}
            />
          </>
        }
      >
        {canPickUser && (
          <UserPicker
            value={draftUser}
            onChange={setDraftUser}
            className="w-full sm:w-52"
          />
        )}
        <FilterDropdown
          icon={<BookOpen className="h-4 w-4" />}
          value={draftProblemId}
          options={problemOptions}
          onChange={setDraftProblemId}
          className="w-[260px]"
        />
        <FilterDropdown
          icon={<Code2 className="h-4 w-4" />}
          value={draftLanguage}
          options={languageOptions}
          onChange={setDraftLanguage}
          className="w-[220px]"
        />
        <FilterDropdown
          icon={<ListFilter className="h-4 w-4" />}
          value={draftStatus}
          options={statusOptions}
          onChange={(next) =>
            setDraftStatus(next as SubmissionStatusFilterValue)
          }
          className="w-[220px]"
        />
        <FilterDropdown
          icon={<CircleCheck className="h-4 w-4" />}
          value={draftVerdict}
          options={verdictOptions}
          onChange={(next) => setDraftVerdict(next as VerdictFilterValue)}
          className="w-[220px]"
        />
      </FilterBar>

      <BulkRejudgeBar bulk={bulk} contestId={contestId} />
      <CompareSelectionBar compare={compare} contestId={contestId} />

      {/* Table */}
      <div className="border rounded-lg overflow-hidden">
        <QueryView
          query={submissionsQuery}
          loading={
            <div
              role="status"
              aria-busy
              className="flex items-center justify-center py-16"
            >
              <span className="sr-only">{t('common.loading')}</span>
              <span className="h-5 w-5 rounded-full border-2 border-primary border-t-transparent animate-spin" />
            </div>
          }
          idle={<SignInPrompt />}
          failure={t('submissions.loadFailed')}
        >
          {(result) => (
            <SubmissionsTable
              submissions={result.data}
              // Rows of other people (a public submissions list) say whose
              // they are.
              columns={
                result.data.some((s) => s.user_id !== user?.id)
                  ? SubmissionsTable.peerColumns
                  : SubmissionsTable.fullColumns
              }
              {...(compare.tableSelection ?? bulk.tableSelection)}
              linkBuilder={(sub) =>
                `/contests/${contestId}/submissions/${sub.id}`
              }
            />
          )}
        </QueryView>
      </div>

      <SubmissionListPager
        pagination={pagination}
        page={pages.page}
        hasPrevious={pages.hasPrevious}
        onNext={pages.next}
        onPrevious={pages.previous}
      />
    </div>
  );
}
