import { useAuth } from '@broccoli/web-sdk/auth';
import type {
  QueryFailure,
  QueryState,
  RegistryChoice,
} from '@broccoli/web-sdk/hooks';
import { Slot } from '@broccoli/web-sdk/slot';
import type {
  Submission,
  SubmissionSummary,
} from '@broccoli/web-sdk/submission';

import { CodeEditor, type EditorFile } from '@/components/CodeEditor';
import type { ProblemLanguages } from '@/features/problem/utils/submit-closure';
import { RecentSubmissionOverview } from '@/features/submission/components/RecentSubmissionOverview';
import { TargetWorkerSelector } from '@/features/submission/components/TargetWorkerSelector';
import type { SubmissionEntry } from '@/features/submission/hooks/use-submissions';

interface ProblemCodingTabProps {
  isCodeFullscreen: boolean;
  onToggleFullscreen: () => void;
  onSubmit: (files: EditorFile[], language: string) => void;
  onRun: (
    files: EditorFile[],
    language: string,
    customTestCases: { input: string; expected_output?: string | null }[],
  ) => void;
  latestRun: SubmissionEntry | null;
  storageKey: string;
  contestType: string;
  onContestTypeChange?: (value: string) => void;
  /** The contest types to judge a practice submission as, the chosen one kept. */
  contestTypes?: RegistryChoice[];
  submissionFormat?: Record<string, string[]> | null;
  languages: QueryState<ProblemLanguages>;
  latestSubmission: Submission | null;
  submissionHistory: SubmissionSummary[];
  submissionHistoryError: QueryFailure | null;
  submissions?: SubmissionEntry[];
  isSubmitting: boolean;
  overviewVisibleCount?: number;
  submissionDetailLinkBuilder?: (submissionId: number) => string;
  contestId?: number;
  problemId: number;
  /**
   * When non-null, the user is admin (`system:admin`) and the worker-pin
   * selector is shown. The array contains currently pinned worker IDs.
   */
  targetWorkers?: string[] | null;
  onTargetWorkersChange?: (next: string[]) => void;
}

export function ProblemCodingTab({
  isCodeFullscreen,
  onToggleFullscreen,
  onSubmit,
  onRun,
  latestRun,
  storageKey,
  contestType,
  onContestTypeChange,
  contestTypes,
  submissionFormat,
  languages,
  latestSubmission,
  submissionHistory,
  submissionHistoryError,
  submissions,
  isSubmitting,
  overviewVisibleCount,
  submissionDetailLinkBuilder,
  contestId,
  problemId,
  targetWorkers,
  onTargetWorkersChange,
}: ProblemCodingTabProps) {
  const { user } = useAuth();
  return (
    // Explicit row tracks. Stacked below lg, the editor keeps a usable height
    // of its own (Monaco is height: 100%, so an auto row would collapse it)
    // and the panel scrolls to the submissions under it; side by side from
    // lg, both fit the screen.
    <div
      className={`grid flex-1 grid-cols-1 gap-4 p-4 lg:grid-cols-5 lg:gap-6 lg:p-6 ${isCodeFullscreen ? 'grid-rows-1 overflow-hidden' : 'grid-rows-[minmax(28rem,1fr)_auto] overflow-y-auto lg:grid-rows-1 lg:overflow-hidden'}`}
    >
      <div
        className={`flex flex-col overflow-hidden ${isCodeFullscreen ? 'lg:col-span-5' : 'lg:col-span-3'}`}
      >
        {targetWorkers != null && onTargetWorkersChange && (
          <div className="mb-2">
            <TargetWorkerSelector
              selected={targetWorkers}
              onChange={onTargetWorkersChange}
              disabled={isSubmitting}
            />
          </div>
        )}
        <CodeEditor
          onSubmit={onSubmit}
          onRun={onRun}
          latestRun={latestRun}
          isFullscreen={isCodeFullscreen}
          onToggleFullscreen={onToggleFullscreen}
          storageKey={storageKey}
          contestType={contestType}
          onContestTypeChange={onContestTypeChange}
          contestTypes={contestTypes}
          submissionFormat={submissionFormat}
          languages={languages}
        />
      </div>

      {!isCodeFullscreen && (
        <div className="flex min-h-0 flex-col gap-2 overflow-y-auto lg:col-span-2">
          <RecentSubmissionOverview
            entries={submissions ?? []}
            history={submissionHistory}
            historyError={submissionHistoryError}
            isSubmitting={isSubmitting}
            visibleCount={overviewVisibleCount}
            linkBuilder={submissionDetailLinkBuilder}
            allLink={
              contestId && user
                ? `/contests/${contestId}/submissions?problem=${problemId}&user=${user.id}`
                : undefined
            }
          />
          <Slot
            name="problem-detail.sidebar"
            as="div"
            className="flex flex-col gap-2"
            slotProps={{
              submission: latestSubmission,
              submissions,
              contestId,
              problemId,
            }}
          />
        </div>
      )}
    </div>
  );
}
