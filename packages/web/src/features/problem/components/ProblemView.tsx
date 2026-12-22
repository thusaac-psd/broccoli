import {
  useApiClient,
  useErrorMessage,
  useServerTimeReached,
} from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { submitClosesAt } from '@broccoli/web-sdk/contest';
import {
  loadedData,
  PLUGIN_OUTAGE_POLL_MS,
  registryChoices,
  useQueryState,
  useRegistries,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  contestChannel,
  SITE_CHANNEL,
  useLiveQuery,
} from '@broccoli/web-sdk/live';
import {
  CONTEST_MANAGE,
  PROBLEM_EDIT,
  SYSTEM_ADMIN,
} from '@broccoli/web-sdk/permissions';
import {
  isProblemContentQuery,
  type StoredText,
  storedTextOf,
  storedTextStateKey,
  useProblemPresentation,
} from '@broccoli/web-sdk/problem';
import type { SubmissionSummary } from '@broccoli/web-sdk/submission';
import {
  LIST_POLL_MS,
  listPollPace,
  submissionViewKeys,
  SubmitGatingProvider,
  useSubmitGate,
} from '@broccoli/web-sdk/submission';
import { QueryErrorState, Timestamp } from '@broccoli/web-sdk/ui';
import { saveBlob } from '@broccoli/web-sdk/utils';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useState } from 'react';
import { useSearchParams } from 'react-router';
import { toast } from 'sonner';

import type { EditorFile } from '@/components/CodeEditor';
import { ProblemClarifications } from '@/features/clarification/components/ProblemClarifications';
import { ContestRegisterGate } from '@/features/contest/components/ContestRegisterGate';
import { SubmitClosureNotice } from '@/features/contest/components/PluginOutageNotice';
import { useContestInfo } from '@/features/contest/hooks/use-contest-info';
import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';
import { useMyContestWindow } from '@/features/contest/hooks/use-my-contest-window';
import { useProblemLanguages } from '@/features/problem/hooks/use-supported-languages';
import { submitInFlight } from '@/features/submission/hooks/submission-entries';
import { useRestoreSubmissionScroll } from '@/features/submission/hooks/use-submission-navigation';
import { useSubmissions } from '@/features/submission/hooks/use-submissions';
import { copyText } from '@/lib/clipboard';

import { fetchProblem, fetchSampleCase } from '../api/problem-scope';
import type { SampleContentMap } from '../utils/sample-contents';
import { problemClosed, submitClosure } from '../utils/submit-closure';
import { ProblemCodingTab } from './ProblemCodingTab';
import { ProblemContentTabs, type ProblemViewTab } from './ProblemContentTabs';
import { ProblemDescriptionTab } from './ProblemDescriptionTab';
import { ProblemEditTab } from './ProblemEditTab';
import { ProblemViewHeader } from './ProblemViewHeader';

const INLINE_SAMPLE_MAX_SIZE = 1024;
const RECENT_SUBMISSION_OVERVIEW_COUNT = 3;

const NO_SAMPLE_CONTENTS: SampleContentMap = {};
type CopiedNotice = { text: string; top: number; left: number } | null;
type ProblemRouteTab = ProblemViewTab | 'edit';

interface ProblemViewProps {
  problemId: number;
  contestId?: number;
}

/**
 * One problem's page. The router keeps a page mounted when only its params
 * change, so moving to another problem would hand the new one everything
 * held for the last (an open dialog's choice, the code being run, copied
 * notices). Keyed by the problem, the page and all it holds start afresh.
 */
export default function ProblemView(props: ProblemViewProps) {
  return (
    <ProblemPage
      key={`${props.contestId ?? 'practice'}:${props.problemId}`}
      {...props}
    />
  );
}

function ProblemPage({ problemId, contestId }: ProblemViewProps) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const { user } = useAuth();
  const authReady = useAuthReady();
  const presentation = useProblemPresentation(contestId, user?.id);
  // While the contest's plugin is out, what it governs of the problem is
  // unavailable and submissions are refused, so the page says so in place
  // of both.
  const { contest, isLoading: contestLoading } = useContestInfo(
    contestId ?? Number.NaN,
  );
  const myWindow = useMyContestWindow(contest);
  // A contestant who starts late reads no problem before their own start:
  // the page counts down to it instead, and loads the problem then.
  const ownStartMs =
    myWindow && !user?.permissions.includes(CONTEST_MANAGE)
      ? Date.parse(myWindow.starts_at)
      : null;
  const ownStarted = useServerTimeReached(ownStartMs);
  const awaitingOwnStart = ownStartMs !== null && !ownStarted;
  const allowed =
    presentation.allowedProblemIds === null ||
    presentation.allowedProblemIds.includes(problemId);
  const queryClient = useQueryClient();
  const scope = contestId ? 'contest' : 'practice';
  const viewerKey = viewerCacheKey(user);
  const [searchParams, setSearchParams] = useSearchParams();

  const [isCodeFullscreen, setIsCodeFullscreen] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [copiedNotice, setCopiedNotice] = useState<CopiedNotice>(null);
  const [contestType, setContestType] = useState<string | undefined>(undefined);
  const [targetWorkers, setTargetWorkers] = useState<string[]>([]);
  const apiClient = useApiClient();
  const registries = useQueryState(useRegistries());
  const canPinWorker = !!user?.permissions.includes(SYSTEM_ADMIN);

  const rawTab = searchParams.get('tab');
  const routeTab: ProblemRouteTab =
    rawTab === 'coding' || rawTab === 'edit' || rawTab === 'description'
      ? rawTab
      : 'description';
  const showEditPage = routeTab === 'edit';
  const activeTab: ProblemViewTab =
    routeTab === 'coding' ? 'coding' : 'description';

  const setRouteTab = useCallback(
    (tab: ProblemRouteTab) => {
      const nextParams = new URLSearchParams(searchParams);
      if (tab === 'description') {
        nextParams.delete('tab');
      } else {
        nextParams.set('tab', tab);
      }
      setSearchParams(nextParams);
    },
    [searchParams, setSearchParams],
  );

  // What the server serves of a contest problem depends on whether the
  // contest's plugin is out (it withholds what the plugin governs), so the
  // problem is read again whenever the polled contest says that changed. A
  // problem on its own keeps the key the submission page shares.
  const problemKey = contestId
    ? ([
        'problem',
        problemId,
        contestId,
        viewerKey,
        contest?.plugin_outage?.state ?? null,
      ] as const)
    : (['problem', problemId, null, viewerKey] as const);
  const problemQuery = useLiveQuery({
    queryKey: problemKey,
    enabled:
      authReady &&
      allowed &&
      // A contest problem waits for the contest and the viewer's own
      // window, which say whether their own start has come.
      !contestLoading &&
      myWindow !== undefined &&
      !awaitingOwnStart &&
      Number.isFinite(problemId),
    queryFn: ({ signal }) =>
      fetchProblem(apiClient, problemId, contestId, signal),
    // While a plugin its submissions need is out, asked whether it is back,
    // so the page opens submissions again once it is (a contest's own
    // outage is polled by `useContestInfo`).
    pace: (problem: Awaited<ReturnType<typeof fetchProblem>> | undefined) =>
      problemClosed(scope, problem) ? PLUGIN_OUTAGE_POLL_MS : false,
    live: { pollOnly: 'a plugin coming back says nothing on the stream' },
  });
  const { data: problem, error } = problemQuery;
  // A first load that failed shows its failure while it is asked again.
  const problemState = useQueryState(problemQuery);
  const isLoading = problemState.status === 'loading';
  // The languages open to write in, which the editor offers, read from the
  // same answers as the closure: with none open there is nothing to submit.
  const languagesQuery = useProblemLanguages(problem);
  const languages = useQueryState(languagesQuery);
  const closure = submitClosure(
    scope,
    contest?.plugin_outage,
    problem,
    languagesQuery.data,
  );
  // What the contest's plugin governs of the problem is withheld with it.
  const contestOutage = closure?.kind === 'contest' ? closure.outage : null;

  useEffect(() => {
    if (allowed || !user) return;
    const filter = {
      predicate: (query: { queryKey: readonly unknown[] }) =>
        isProblemContentQuery(query.queryKey, user.id, new Set([problemId])),
    };
    void queryClient
      .cancelQueries(filter)
      .then(() => queryClient.removeQueries(filter));
  }, [allowed, problemId, queryClient, user]);

  useRestoreSubmissionScroll(!isLoading);
  // Only for the problem's label; the page does not depend on it.
  const contestProblems = useContestProblems(contestId).data;

  const historyQuery = useLiveQuery<SubmissionSummary[]>({
    queryKey: submissionViewKeys.list(
      'problem-recent',
      contestId,
      problemId,
      user?.id,
    ),
    enabled: Number.isFinite(problemId) && !!user,
    queryFn: async () => {
      if (!user) return [];

      if (contestId) {
        const { data, error } = await apiClient.GET(
          '/contests/{id}/submissions',
          {
            params: {
              path: { id: contestId },
              query: {
                user_id: user.id,
                problem_id: problemId,
                per_page: 20,
                sort_by: 'created_at',
                sort_order: 'desc',
              },
            },
          },
        );
        if (error) throw error;
        return data.data;
      }

      const { data, error } = await apiClient.GET('/submissions', {
        params: {
          query: {
            user_id: user.id,
            problem_id: problemId,
            per_page: 20,
            sort_by: 'created_at',
            sort_order: 'desc',
          },
        },
      });
      if (error) throw error;
      return data.data;
    },
    // A submission made before the viewer left this page and came back is
    // polled by no entry of this mount: re-read the history until every row
    // it shows is settled.
    pace: listPollPace,
    // Every row is the viewer's own, whose results they hear at once.
    live: {
      channel: contestId ? contestChannel(contestId) : SITE_CHANNEL,
      topics: 'submission',
      spreadMs: 0,
      minIntervalMs: LIST_POLL_MS,
    },
  });
  const submissionHistory = historyQuery.data ?? [];
  const historyState = useQueryState(historyQuery);
  const submissionHistoryError =
    historyState.status === 'error' ? historyState : null;

  const samplesQuery = useQuery<SampleContentMap>({
    queryKey: [
      'problem-sample-contents',
      problemId,
      contestId ?? null,
      viewerKey,
      problem?.samples.map((sample) => [
        sample.id,
        sample.input_size,
        sample.output_size,
      ]),
    ],
    enabled: allowed && !error && Number.isFinite(problemId) && !!problem,
    queryFn: async ({ signal }) => {
      if (!problem) return {} as SampleContentMap;

      const entries = await Promise.all(
        problem.samples.map(async (sample) => {
          const shouldLoadInput = sample.input_size <= INLINE_SAMPLE_MAX_SIZE;
          const shouldLoadOutput = sample.output_size <= INLINE_SAMPLE_MAX_SIZE;

          if (!shouldLoadInput && !shouldLoadOutput) {
            return [sample.id, {}] as const;
          }

          const data = await fetchSampleCase(
            apiClient,
            problemId,
            contestId,
            sample.id,
            signal,
          );
          return [
            sample.id,
            {
              input: shouldLoadInput ? data.input : undefined,
              output: shouldLoadOutput ? data.expected_output : undefined,
            },
          ] as const;
        }),
      );

      return Object.fromEntries(entries) as SampleContentMap;
    },
  });
  // A sample without inline content offers a download instead, so samples
  // still work when their content could not be loaded here.
  const sampleContents = samplesQuery.isSuccess
    ? samplesQuery.data
    : NO_SAMPLE_CONTENTS;

  const submissions = useSubmissions({ problemId, contestId });

  const getSampleCaseData = useCallback(
    (tcId: number) => fetchSampleCase(apiClient, problemId, contestId, tcId),
    [apiClient, problemId, contestId],
  );

  const onDownloadSample = useCallback(
    async (tcId: number, sampleIndex: number, type: 'input' | 'output') => {
      let data;
      try {
        data = await getSampleCaseData(tcId);
      } catch (err) {
        toast.error(errorMessage(err, t('problem.sampleLoadFailed')));
        return;
      }

      const body = type === 'input' ? data.input : data.expected_output;
      const content = storedTextOf(body);
      if (content === undefined) {
        toast.error(t(storedTextStateKey(body) ?? 'problem.sampleLoadFailed'));
        return;
      }
      const ext = type === 'input' ? 'in' : 'out';
      const fileName = `sample${sampleIndex}.${ext}`;
      const blob = new Blob([content], { type: 'text/plain;charset=utf-8' });
      saveBlob(blob, fileName);
    },
    [errorMessage, getSampleCaseData, t],
  );

  const onCopySample = useCallback(
    async (
      tcId: number,
      sampleIndex: number,
      type: 'input' | 'output',
      anchorEl: HTMLElement,
      inlineContent?: StoredText,
    ) => {
      let body = inlineContent;
      if (body === undefined) {
        let data;
        try {
          data = await getSampleCaseData(tcId);
        } catch (err) {
          toast.error(errorMessage(err, t('problem.sampleLoadFailed')));
          return;
        }
        body = type === 'input' ? data.input : data.expected_output;
      }
      const content = storedTextOf(body);
      if (content === undefined) {
        toast.error(t(storedTextStateKey(body) ?? 'problem.sampleLoadFailed'));
        return;
      }

      if (!(await copyText(content))) {
        toast.error(t('common.copyFailed'));
        return;
      }

      const key = `${type}-${tcId}`;
      setCopiedKey(key);
      const ext = type === 'input' ? 'in' : 'out';
      const rect = anchorEl.getBoundingClientRect();
      setCopiedNotice({
        text: t('problem.copied', { file: `sample${sampleIndex}.${ext}` }),
        top: rect.top - 8,
        left: rect.left + rect.width / 2,
      });

      window.setTimeout(() => {
        setCopiedKey((current) => (current === key ? null : current));
      }, 1200);
      window.setTimeout(() => {
        setCopiedNotice((current) =>
          current?.text ===
          t('problem.copied', { file: `sample${sampleIndex}.${ext}` })
            ? null
            : current,
        );
      }, 1500);
    },
    [errorMessage, getSampleCaseData, t],
  );

  const effectiveContestType =
    contestType ?? problem?.default_contest_type ?? '';

  const handleSubmit = useCallback(
    (files: EditorFile[], language: string) => {
      submissions.submit(
        files.map(({ filename, content }) => ({ filename, content })),
        language,
        effectiveContestType || undefined,
        canPinWorker && targetWorkers.length > 0 ? targetWorkers : undefined,
      );
    },
    [submissions, effectiveContestType, canPinWorker, targetWorkers],
  );

  const handleRun = useCallback(
    (
      files: EditorFile[],
      language: string,
      customTestCases: { input: string; expected_output?: string | null }[],
    ) => {
      submissions.run(
        files.map(({ filename, content }) => ({ filename, content })),
        language,
        customTestCases,
      );
    },
    [submissions],
  );

  const storageKey = contestId
    ? `contest-${contestId}-problem-${problemId}`
    : `problem-${problemId}`;

  // In a contest the header names the problem by its label once the
  // contest's problems load, and never by its id in the meantime.
  const headerId = contestId
    ? (contestProblems?.find((item) => item.problem_id === problemId)?.label ??
      '—')
    : problem
      ? String(problem.id)
      : '—';
  const submissionDetailLinkBuilder = useCallback(
    (submissionId: number) =>
      contestId
        ? `/contests/${contestId}/submissions/${submissionId}`
        : `/submissions/${submissionId}`,
    [contestId],
  );

  const latestEntry = submissions.submissionEntries[0] ?? null;
  const latestSubmission = latestEntry?.submission ?? null;
  const isSubmitting = submissions.isAnySubmitting;
  // The server refuses a contest submission or test run after the
  // contest's end, or the viewer's own when an organizer timed them apart
  // from it, unless they manage the contest.
  const submitEndsAt =
    contest && !user?.permissions.includes(CONTEST_MANAGE)
      ? submitClosesAt(contest, myWindow)
      : null;
  // Submit and Run open at a late starter's own start too.
  const submitOpensAt = ownStartMs;
  const canEdit = !!user && user.permissions.includes(PROBLEM_EDIT);

  // A link to the editor waits for the session before deciding whether the
  // viewer may edit, so it is not sent back while the user still loads.
  useEffect(() => {
    if (routeTab === 'edit' && authReady && !canEdit) {
      setRouteTab('description');
    }
  }, [routeTab, authReady, canEdit, setRouteTab]);

  if (!problemId || Number.isNaN(problemId)) {
    return (
      <div className="flex flex-col gap-4 p-6">
        <h1 className="text-2xl font-bold">{t('problem.notFound')}</h1>
      </div>
    );
  }

  if (!allowed) {
    return (
      <div className="p-6 text-sm text-muted-foreground">
        {t('problem.notAvailableNow')}
      </div>
    );
  }

  if (awaitingOwnStart && myWindow) {
    return (
      <div className="p-6 text-sm text-muted-foreground">
        {t('problem.ownStartPending')} <Timestamp value={myWindow.starts_at} />
      </div>
    );
  }

  // The contest says its plugin is out: what that plugin governs of the
  // problem is withheld, so there is nothing to wait for.
  if (contestOutage && !problem) {
    return (
      <div className="flex flex-col flex-1 min-h-0">
        <ProblemViewHeader
          problem={undefined}
          headerId={headerId}
          contestId={contestId}
          withheld={<SubmitClosureNotice closure={closure} />}
        />
      </div>
    );
  }

  if (problemState.status === 'error') {
    return (
      <QueryErrorState
        className="p-6"
        state={problemState}
        notFound={t('problem.notFound')}
        failure={t('problem.loadFailed')}
      />
    );
  }

  const header = (
    <ProblemViewHeader
      problem={error ? undefined : problem}
      registries={loadedData(registries)}
      headerId={headerId}
      contestId={contestId}
    />
  );

  if (showEditPage) {
    return (
      <div className="flex flex-col flex-1 min-h-0">
        {header}
        <div className="flex-1 min-h-0">
          <ProblemEditTab
            problemId={problemId}
            onBack={() => setRouteTab('description')}
          />
        </div>
      </div>
    );
  }

  return (
    <SubmitGatingProvider>
      <ProblemLoadedGate loaded={!!problem} />
      <ContestTimeNotStartedGate opensAt={submitOpensAt} />
      <ContestEndedGate endsAt={submitEndsAt} />
      <SubmitInFlightGate
        inFlight={submitInFlight(submissions.submissionEntries)}
      />
      <div className="flex flex-col flex-1 min-h-0">
        {copiedNotice && (
          <div
            className="fixed z-50 -translate-x-1/2 -translate-y-full rounded-md border bg-background px-3 py-1.5 text-sm shadow-sm"
            style={{ top: copiedNotice.top, left: copiedNotice.left }}
          >
            {copiedNotice.text || t('problem.copiedSimple')}
          </div>
        )}

        {header}
        <SubmitClosureNotice closure={closure} className="mx-4 mb-4 md:mx-6" />
        {contestId && problem && (
          <ProblemClarifications
            contestId={contestId}
            problemId={problemId}
            className="mx-4 mb-4 md:mx-6"
          />
        )}

        <ProblemContentTabs
          activeTab={activeTab}
          onTabChange={setRouteTab}
          canEdit={canEdit}
          onEdit={() => setRouteTab('edit')}
          descriptionContent={
            <div className="flex-1 overflow-y-auto p-6">
              <div className="mx-auto max-w-4xl">
                <ProblemDescriptionTab
                  problem={problem}
                  contestId={contestId}
                  isLoading={isLoading}
                  hasError={!!error}
                  sampleContents={sampleContents}
                  copiedKey={copiedKey}
                  onCopySample={onCopySample}
                  onDownloadSample={onDownloadSample}
                />
              </div>
            </div>
          }
          codingContent={
            // Submissions are refused while a plugin they need is out.
            closure ? null : (
              <ContestRegisterGate contestId={contestId}>
                <ProblemCodingTab
                  isCodeFullscreen={isCodeFullscreen}
                  onToggleFullscreen={() =>
                    setIsCodeFullscreen(!isCodeFullscreen)
                  }
                  onSubmit={handleSubmit}
                  onRun={handleRun}
                  latestRun={submissions.latestRun}
                  storageKey={storageKey}
                  contestType={effectiveContestType}
                  onContestTypeChange={!contestId ? setContestType : undefined}
                  contestTypes={
                    !contestId
                      ? registryChoices(
                          loadedData(registries)?.contest_types,
                          effectiveContestType,
                        )
                      : undefined
                  }
                  submissionFormat={problem?.submission_format}
                  languages={languages}
                  latestSubmission={latestSubmission}
                  submissionHistory={submissionHistory}
                  submissionHistoryError={submissionHistoryError}
                  submissions={submissions.submissionEntries}
                  isSubmitting={isSubmitting}
                  overviewVisibleCount={RECENT_SUBMISSION_OVERVIEW_COUNT}
                  submissionDetailLinkBuilder={submissionDetailLinkBuilder}
                  contestId={contestId}
                  problemId={problemId}
                  targetWorkers={canPinWorker ? targetWorkers : null}
                  onTargetWorkersChange={
                    canPinWorker ? setTargetWorkers : undefined
                  }
                />
              </ContestRegisterGate>
            )
          }
        />
      </div>
    </SubmitGatingProvider>
  );
}

/**
 * Closes Submit and Run once the contest has ended by the server's clock,
 * for a viewer the server would refuse then (one who does not manage the
 * contest), saying why.
 */
function ContestEndedGate({ endsAt }: { endsAt: number | null }) {
  const { t } = useTranslation();
  const ended = useServerTimeReached(endsAt);
  useSubmitGate(
    'contest-ended',
    ended,
    ended ? t('problem.contestEnded') : undefined,
    { blocksRun: true },
  );
  return null;
}

/**
 * Holds Submit and Run back until a late starter's own start by the server's
 * clock, saying why: the server refuses both until then.
 */
function ContestTimeNotStartedGate({ opensAt }: { opensAt: number | null }) {
  const { t } = useTranslation();
  const reached = useServerTimeReached(opensAt);
  const waiting = opensAt !== null && !reached;
  useSubmitGate(
    'contest-time-not-started',
    waiting,
    waiting ? t('problem.contestTimeNotStarted') : undefined,
    { blocksRun: true },
  );
  return null;
}

/** Holds Submit back while a submission is on its way to the server. */
function SubmitInFlightGate({ inFlight }: { inFlight: boolean }) {
  useSubmitGate('submit-in-flight', inFlight);
  return null;
}

/** Holds Submit back until the problem it submits to has loaded. */
function ProblemLoadedGate({ loaded }: { loaded: boolean }) {
  useSubmitGate('problem-loaded', !loaded);
  return null;
}
