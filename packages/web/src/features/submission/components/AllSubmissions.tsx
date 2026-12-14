import { useApiClient } from '@broccoli/web-sdk/api';
import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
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
  FilterBar,
  FilterDropdown,
  Input,
  QueryView,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { CircleCheck, Code2, ListFilter, Search } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router';

import {
  ContestPicker,
  ProblemPicker,
  UserPicker,
} from '@/components/RecordPickers';
import { useSupportedLanguages } from '@/features/problem/hooks/use-supported-languages';
import {
  fetchAllPages,
  MAX_PER_PAGE,
} from '@/features/submission/api/fetch-all-pages';
import { fetchContestSubmissions } from '@/features/submission/api/fetch-contest-submissions';
import {
  fetchSubmissions,
  type SubmissionListPage,
  type SubmissionPageParams,
} from '@/features/submission/api/fetch-submissions';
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

const PER_PAGE = 25;
const SEARCH_DEBOUNCE_MS = 300;

function parseId(value: string | null): number | null {
  return value && /^\d+$/.test(value) ? Number(value) : null;
}

function parseStatus(value: string | null): SubmissionStatusFilterValue {
  return SUBMISSION_STATUS_FILTER_OPTIONS.includes(
    value as SubmissionStatusFilterValue,
  )
    ? (value as SubmissionStatusFilterValue)
    : 'all';
}

export function AllSubmissions() {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const [searchParams, setSearchParams] = useSearchParams();

  const pages = useCursorPages();
  const appliedQ = (searchParams.get('q') ?? '').trim();
  const appliedLanguage = searchParams.get('language') ?? null;
  const appliedStatus = parseStatus(searchParams.get('status'));
  const appliedVerdict = parseVerdictFilter(searchParams.get('verdict'));
  const appliedContest = parseId(searchParams.get('contest'));
  const appliedProblem = parseId(searchParams.get('problem'));
  const appliedUser = parseId(searchParams.get('user'));

  const [searchInput, setSearchInput] = useState(appliedQ);
  const lastUserEditRef = useRef<number>(0);

  // Sync the input back when URL changes externally (e.g. browser back/forward),
  // but not when the user is actively typing.
  useEffect(() => {
    const sinceLastEdit = performance.now() - lastUserEditRef.current;
    if (sinceLastEdit > SEARCH_DEBOUNCE_MS + 50) {
      setSearchInput(appliedQ);
    }
  }, [appliedQ]);

  const updateSearchParams = useCallback(
    (
      updates: {
        q?: string | null;
        language?: string | null;
        status?: SubmissionStatusFilterValue;
        verdict?: VerdictFilterValue;
        contest?: number | null;
        problem?: number | null;
        user?: number | null;
      },
      options?: { replace?: boolean },
    ) => {
      const next = new URLSearchParams(searchParams);
      for (const key of ['contest', 'problem', 'user'] as const) {
        const value = updates[key];
        if (value === undefined) continue;
        if (value === null) next.delete(key);
        else next.set(key, String(value));
      }
      const nextQ = updates.q === undefined ? appliedQ : updates.q;
      const nextLanguage =
        updates.language === undefined ? appliedLanguage : updates.language;
      const nextStatus = updates.status ?? appliedStatus;
      const nextVerdict = updates.verdict ?? appliedVerdict;

      // Any filter change starts the list over.
      next.delete('cursor');

      if (nextQ && nextQ.trim()) next.set('q', nextQ.trim());
      else next.delete('q');

      if (nextLanguage) next.set('language', nextLanguage);
      else next.delete('language');

      if (nextStatus !== 'all') next.set('status', nextStatus);
      else next.delete('status');

      if (nextVerdict !== 'all') next.set('verdict', nextVerdict);
      else next.delete('verdict');

      setSearchParams(next, { replace: options?.replace ?? false });
    },
    [
      appliedLanguage,
      appliedQ,
      appliedStatus,
      appliedVerdict,
      searchParams,
      setSearchParams,
    ],
  );

  // Debounce the text input -> URL.
  useEffect(() => {
    const trimmed = searchInput.trim();
    if (trimmed === appliedQ) return;
    const handle = setTimeout(() => {
      updateSearchParams({ q: trimmed || null }, { replace: true });
    }, SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(handle);
  }, [appliedQ, searchInput, updateSearchParams]);

  const languages = useSupportedLanguages();

  const filters = {
    q: appliedQ || null,
    language: appliedLanguage,
    status: toSubmissionStatus(appliedStatus),
    verdict: toVerdictParam(appliedVerdict),
    problemId: appliedProblem,
    userId: appliedUser,
  };
  // A contest's submissions are listed where that contest lists them.
  const fetchPage = (page: SubmissionPageParams) =>
    appliedContest === null
      ? fetchSubmissions(apiClient, { ...filters, ...page })
      : fetchContestSubmissions(apiClient, {
          ...filters,
          ...page,
          contestId: appliedContest,
        });
  const submissionsQuery = useQuery({
    queryKey: submissionViewKeys.list(
      'admin',
      appliedQ,
      String(appliedLanguage ?? 'all'),
      appliedStatus,
      appliedVerdict,
      pages.cursor,
      String(appliedContest ?? 'all'),
      String(appliedProblem ?? 'all'),
      String(appliedUser ?? 'all'),
    ),
    queryFn: () =>
      fetchPage({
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
    listKey: submissionViewKeys.list('admin'),
    filterKey: ['all', filters, appliedContest],
    fetchMatching: () =>
      fetchAllPages((cursor) =>
        fetchPage({
          cursor,
          per_page: MAX_PER_PAGE,
          sort_by: 'created_at',
          sort_order: 'desc',
        }),
      ),
  });

  const compare = useCompareSelection();

  const pagination = submissionsQuery.data?.pagination;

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
          appliedLanguage !== null ||
          appliedStatus !== 'all' ||
          appliedVerdict !== 'all' ||
          appliedContest !== null ||
          appliedProblem !== null ||
          appliedUser !== null
        }
        onClear={() => {
          setSearchInput('');
          updateSearchParams({
            q: null,
            language: null,
            status: 'all',
            verdict: 'all',
            contest: null,
            problem: null,
            user: null,
          });
        }}
        search={
          <div className="relative">
            <Search className="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground" />
            <Input
              aria-label={t('submissions.filters.searchPlaceholder')}
              type="search"
              placeholder={t('submissions.filters.searchPlaceholder')}
              value={searchInput}
              onChange={(e) => {
                lastUserEditRef.current = performance.now();
                setSearchInput(e.target.value);
              }}
              className="h-8 pl-8"
            />
          </div>
        }
        actions={
          <>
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
        <FilterDropdown
          icon={<Code2 className="h-4 w-4" />}
          value={appliedLanguage ?? 'all'}
          options={languageOptions}
          onChange={(next) =>
            updateSearchParams({
              language: next === 'all' ? null : next,
            })
          }
          className="w-[200px]"
        />
        <FilterDropdown
          icon={<ListFilter className="h-4 w-4" />}
          value={appliedStatus}
          options={statusOptions}
          onChange={(next) =>
            updateSearchParams({
              status: next as SubmissionStatusFilterValue,
            })
          }
          className="w-[200px]"
        />
        <FilterDropdown
          icon={<CircleCheck className="h-4 w-4" />}
          value={appliedVerdict}
          options={verdictOptions}
          onChange={(next) =>
            updateSearchParams({ verdict: next as VerdictFilterValue })
          }
          className="w-[200px]"
        />
        <ContestPicker
          value={appliedContest}
          onChange={(contest) =>
            updateSearchParams({
              contest,
              // A problem picked by its label in one contest means nothing in another.
              problem: contest === appliedContest ? undefined : null,
            })
          }
          className="w-full sm:w-60"
        />
        <ProblemPicker
          value={appliedProblem}
          contestId={appliedContest}
          onChange={(problem) => updateSearchParams({ problem })}
          className="w-full sm:w-60"
        />
        <UserPicker
          value={appliedUser}
          onChange={(user) => updateSearchParams({ user })}
          className="w-full sm:w-52"
        />
      </FilterBar>

      <BulkRejudgeBar bulk={bulk} />
      <CompareSelectionBar compare={compare} />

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
          failure={t('submissions.loadFailed')}
        >
          {(result) => (
            <SubmissionsTable
              submissions={result.data}
              columns={SubmissionsTable.peerColumns}
              {...(compare.tableSelection ?? bulk.tableSelection)}
              linkBuilder={(sub) =>
                sub.contest_id
                  ? `/contests/${sub.contest_id}/submissions/${sub.id}`
                  : `/submissions/${sub.id}`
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
