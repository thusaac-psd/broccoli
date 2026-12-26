import { API_LIMITS, useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { SUBMISSION_VIEW_ALL } from '@broccoli/web-sdk/permissions';
import { useProblemPresentation } from '@broccoli/web-sdk/problem';
import {
  getStatusLabel,
  getVerdictFilterLabel,
  LIST_POLL_MS,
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
  QueryView,
  SearchInput,
  SignInPrompt,
} from '@broccoli/web-sdk/ui';
import { BookOpen, CircleCheck, Code2, ListFilter, X } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router';

import { UserPicker } from '@/components/RecordPickers';
import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';
import { useSupportedLanguages } from '@/features/problem/hooks/use-supported-languages';
import { fetchAllPages } from '@/features/submission/api/fetch-all-pages';
import { fetchContestSubmissions } from '@/features/submission/api/fetch-contest-submissions';
import type { SubmissionListPage } from '@/features/submission/api/fetch-submissions';
import { useCursorPages } from '@/features/submission/hooks/use-cursor-pages';
import { useSubmissionSelection } from '@/features/submission/hooks/use-submission-selection';
import { filterOptions } from '@/features/submission/utils/filter-options';

import { SubmissionListPager } from './SubmissionListPager';
import { SubmissionSelectionBar } from './SubmissionSelectionBar';
import { SubmissionsTable } from './SubmissionsTable';

const PER_PAGE = 20;
const SEARCH_DEBOUNCE_MS = 300;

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

  // The search box applies once typing pauses; every other filter applies
  // as it changes.
  const [draftQ, setDraftQ] = useState(appliedQ);
  const lastEditRef = useRef(0);

  // Follow the URL when it changes from elsewhere (back and forward), but
  // not while the viewer is typing.
  useEffect(() => {
    if (performance.now() - lastEditRef.current > SEARCH_DEBOUNCE_MS + 50) {
      setDraftQ(appliedQ);
    }
  }, [appliedQ]);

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

  useEffect(() => {
    const trimmed = draftQ.trim();
    if (trimmed === appliedQ) return;
    const handle = setTimeout(() => {
      updateSearchParams({ q: trimmed || null }, { replace: true });
    }, SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(handle);
  }, [appliedQ, draftQ, updateSearchParams]);

  // Filter options only; the list itself reports its own failure.
  const problems = useContestProblems(contestId);
  const { hideLabels } = useProblemPresentation(contestId, user?.id);
  const labels = useMemo(
    () =>
      new Map(
        hideLabels ? [] : problems.data?.map((p) => [p.problem_id, p.label]),
      ),
    [hideLabels, problems.data],
  );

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
  const submissionsQuery = useLiveQuery({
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
    pace: (page: SubmissionListPage | undefined) => listPollPace(page?.data),
    live: {
      channel: contestChannel(contestId),
      // A viewer hears when their own submission's result is in, at once.
      // One who may read every submission also hears every new row and
      // result, so their poll slows; another's poll keeps its pace for the
      // other rows it shows. Either reads no faster than the poll would.
      spreadMs: 0,
      minIntervalMs: LIST_POLL_MS,
      livePace: canPickUser ? undefined : null,
    },
  });

  const pagination = submissionsQuery.data?.pagination;

  const selection = useSubmissionSelection({
    matchingCount: pagination?.total ?? undefined,
    fetchMatching: () =>
      fetchAllPages((cursor) =>
        fetchContestSubmissions(apiClient, {
          ...filters,
          cursor,
          per_page: API_LIMITS.pageMax,
          sort_by: 'created_at',
          sort_order: 'desc',
        }),
      ),
  });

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
        onClear={() => {
          setDraftQ('');
          updateSearchParams({
            q: null,
            user: null,
            problem: null,
            language: null,
            status: 'all',
            verdict: 'all',
          });
        }}
        search={
          <SearchInput
            type="search"
            placeholder={t('submissions.filters.searchContestPlaceholder')}
            value={draftQ}
            onChange={(next) => {
              lastEditRef.current = performance.now();
              setDraftQ(next);
            }}
          />
        }
        // The viewer's own rows stay in view on a phone, where the filters
        // fold away.
        actions={
          onlyMine && (
            <Button
              variant="secondary"
              className="h-8 shrink-0"
              onClick={() => updateSearchParams({ user: null })}
            >
              {t('submissions.filters.mine')}
              <X className="ml-1 h-4 w-4" aria-hidden />
            </Button>
          )
        }
      >
        {canPickUser && (
          <UserPicker
            value={appliedUser}
            onChange={(next) => updateSearchParams({ user: next })}
            variant="filter"
          />
        )}
        <FilterDropdown
          icon={<BookOpen className="h-4 w-4" />}
          value={appliedProblemId ? String(appliedProblemId) : 'all'}
          options={problemOptions}
          onChange={(next) =>
            updateSearchParams({
              problem: next === 'all' ? null : Number(next),
            })
          }
        />
        <FilterDropdown
          icon={<Code2 className="h-4 w-4" />}
          value={appliedLanguage ?? 'all'}
          options={languageOptions}
          onChange={(next) =>
            updateSearchParams({ language: next === 'all' ? null : next })
          }
        />
        <FilterDropdown
          icon={<ListFilter className="h-4 w-4" />}
          value={appliedStatus}
          options={statusOptions}
          onChange={(next) =>
            updateSearchParams({ status: next as SubmissionStatusFilterValue })
          }
        />
        <FilterDropdown
          icon={<CircleCheck className="h-4 w-4" />}
          value={appliedVerdict}
          options={verdictOptions}
          onChange={(next) =>
            updateSearchParams({ verdict: next as VerdictFilterValue })
          }
        />
      </FilterBar>

      <SubmissionSelectionBar selection={selection} contestId={contestId} />

      {/* Table */}
      <div className="border rounded-lg overflow-x-auto">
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
              {...selection.tableSelection}
              problemLabel={(id) => labels.get(id)}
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
