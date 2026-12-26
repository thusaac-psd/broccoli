import { useAuth } from '@broccoli/web-sdk/auth';
import type {
  QueryFailure,
  QueryState,
  RegistryChoice,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  getVerdictBadge,
  type Submission,
  type SubmissionSummary,
} from '@broccoli/web-sdk/submission';
import { Badge } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';

import { CodeEditor, type EditorFile } from '@/components/CodeEditor';
import type { CustomRun } from '@/components/custom-run';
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
  customRun: CustomRun;
  onCustomRunChange: (change: (run: CustomRun) => CustomRun) => void;
  codeMaxBytes?: number;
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
  customRun,
  onCustomRunChange,
  codeMaxBytes,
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
          customRun={customRun}
          onCustomRunChange={onCustomRunChange}
          codeMaxBytes={codeMaxBytes}
          latestResult={
            isCodeFullscreen && submissions?.[0] ? (
              <LatestResult entry={submissions[0]} />
            ) : null
          }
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

      {/* Hidden, not taken away, in fullscreen: the plugins in it hold
          Submit back (a cooldown, a used-up limit) and follow each new
          submission. */}
      <div
        className={cn(
          'flex min-h-0 flex-col gap-2 overflow-y-auto lg:col-span-2',
          isCodeFullscreen && 'hidden',
        )}
      >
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
    </div>
  );
}

/** The latest submission's result, for fullscreen, where its card is away. */
function LatestResult({ entry }: { entry: SubmissionEntry }) {
  const { t, lookup } = useTranslation();
  // A refusal said why in a toast, and there is no submission to show.
  if (entry.status === 'rejected' || entry.status === 'error') return null;
  const { submission } = entry;
  const { label, variant } = getVerdictBadge(
    {
      status: submission ? submission.status : 'Pending',
      withheld: submission?.withheld,
      parked_by: submission?.parked_by,
      verdict: submission?.result?.verdict,
    },
    { t, lookup },
  );
  return (
    <Badge role="status" variant={variant} className="text-xs">
      {label}
    </Badge>
  );
}
