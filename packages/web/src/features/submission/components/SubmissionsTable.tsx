import { useLanguageName } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  getVerdictBadge,
  type SubmissionSummary,
} from '@broccoli/web-sdk/submission';
import {
  Badge,
  Button,
  QueryView,
  TABLE_HEAD_ROW,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import {
  cn,
  formatKibibytes,
  getUserDisplayName,
} from '@broccoli/web-sdk/utils';
import {
  Check,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  Inbox,
  Minus,
  Pin,
} from 'lucide-react';
import { useRef, useState } from 'react';
import { Link } from 'react-router';

import { useContestTypeScoring } from '@/features/submission/hooks/use-contest-type-scoring';
import { useSubmissionDetail } from '@/features/submission/hooks/use-submission-detail';
import {
  useRestoreSubmissionScroll,
  useSubmissionNavigation,
} from '@/features/submission/hooks/use-submission-navigation';
import { getSubmissionScoreDisplay } from '@/features/submission/utils/score-display';
import type { MessageKey } from '@/lib/i18n/catalog';

import { SubmissionResult } from './SubmissionResult';

export interface SubmissionsTableColumn {
  key:
    | 'problem'
    | 'user'
    | 'verdict'
    | 'score'
    | 'language'
    | 'time'
    | 'memory'
    | 'submitted';
  align?: 'left' | 'right';
}

const DEFAULT_COLUMNS: SubmissionsTableColumn[] = [
  { key: 'verdict', align: 'left' },
  { key: 'language', align: 'right' },
  { key: 'time', align: 'right' },
  { key: 'memory', align: 'right' },
  { key: 'submitted', align: 'right' },
];

const FULL_COLUMNS: SubmissionsTableColumn[] = [
  { key: 'problem', align: 'left' },
  { key: 'verdict', align: 'left' },
  { key: 'language', align: 'left' },
  { key: 'time', align: 'right' },
  { key: 'memory', align: 'right' },
  { key: 'submitted', align: 'right' },
];

const PEER_COLUMNS: SubmissionsTableColumn[] = [
  { key: 'problem', align: 'left' },
  { key: 'user', align: 'left' },
  { key: 'verdict', align: 'left' },
  { key: 'language', align: 'left' },
  { key: 'time', align: 'right' },
  { key: 'memory', align: 'right' },
  { key: 'submitted', align: 'right' },
];

const COLUMN_HEADERS: Record<SubmissionsTableColumn['key'], MessageKey> = {
  problem: 'overview.problem',
  user: 'overview.user',
  verdict: 'overview.verdict',
  score: 'result.scoreLabel',
  language: 'overview.language',
  time: 'result.timeHeader',
  memory: 'result.memoryHeader',
  submitted: 'overview.submitted',
};

export interface SubmissionsTableProps {
  submissions: SubmissionSummary[];
  /**
   * Which columns to show. Defaults to verdict/language/time/memory/submitted.
   * A score column joins the verdict's when a row's contest type scores.
   */
  columns?: SubmissionsTableColumn[];
  /** If true, rows are expandable and show full submission detail. Default true. */
  expandable?: boolean;
  /** The label a problem has in the contest listed, shown ahead of its title. */
  problemLabel?: (problemId: number) => string | undefined;
  /** Builds a link URL for the #id badge. If omitted, #id is plain text. */
  linkBuilder?: (submission: SubmissionSummary) => string;
  /** Render custom verdict node instead of default badge (used by session entries). */
  renderVerdict?: (submission: SubmissionSummary) => React.ReactNode;
  /** Additional class on the table wrapper. */
  className?: string;
  /** Compact mode: smaller text, tighter padding. */
  compact?: boolean;
  /** Sticky header for scrollable containers. */
  stickyHeader?: boolean;
  /** Message when empty. Defaults to 'No submissions yet'. */
  emptyMessage?: string;
  /** Custom row highlight. */
  rowClassName?: (submission: SubmissionSummary) => string;
  /** Submission ID to auto-expand on mount / when changed. */
  autoExpandId?: number | null;
  /** Custom expanded detail renderer. Return undefined to use default (API fetch). */
  renderExpandedDetail?: (
    submission: SubmissionSummary,
  ) => React.ReactNode | undefined;
  /** Enables checkbox selection on the left side. */
  selectable?: boolean;
  /** Selected submission IDs for controlled selection. */
  selectedSubmissionIds?: ReadonlySet<number>;
  /** Called when a row checkbox is toggled. */
  onToggleSubmissionSelection?: (
    submissionId: number,
    checked: boolean,
  ) => void;
  /** Called when header checkbox toggles all currently visible rows. */
  onToggleSelectVisible?: (submissionIds: number[], checked: boolean) => void;
}

export function SubmissionsTable({
  submissions,
  columns,
  expandable = true,
  problemLabel,
  linkBuilder,
  renderVerdict,
  className,
  compact = false,
  stickyHeader = false,
  emptyMessage,
  rowClassName,
  autoExpandId,
  renderExpandedDetail,
  selectable = false,
  selectedSubmissionIds,
  onToggleSubmissionSelection,
  onToggleSelectVisible,
}: SubmissionsTableProps) {
  const { t } = useTranslation();
  useRestoreSubmissionScroll();
  const [expandedId, setExpandedId] = useState<number | null>(
    autoExpandId ?? null,
  );

  // Track autoExpandId changes
  const prevAutoExpandRef = useRef(autoExpandId);
  if (autoExpandId !== prevAutoExpandRef.current) {
    prevAutoExpandRef.current = autoExpandId;
    if (autoExpandId != null) {
      setExpandedId(autoExpandId);
    }
  }
  const scoringOf = useContestTypeScoring();
  const scored = submissions.some(
    (sub) => scoringOf(sub.contest_type) === 'scores',
  );
  const cols = (columns ?? DEFAULT_COLUMNS).flatMap<SubmissionsTableColumn>(
    (col) =>
      scored && col.key === 'verdict'
        ? [col, { key: 'score', align: 'right' }]
        : [col],
  );
  const colSpan = cols.length + (expandable ? 1 : 0) + (selectable ? 1 : 0);

  const selectedVisibleCount = selectable
    ? submissions.reduce(
        (count, sub) => count + (selectedSubmissionIds?.has(sub.id) ? 1 : 0),
        0,
      )
    : 0;
  const allVisibleSelected =
    selectable &&
    submissions.length > 0 &&
    selectedVisibleCount === submissions.length;
  const partiallyVisibleSelected =
    selectable && selectedVisibleCount > 0 && !allVisibleSelected;

  const px = compact ? 'px-2' : 'px-3';
  const py = compact ? 'py-1.5' : 'py-2';
  const textSize = compact ? 'text-xs' : 'text-sm';

  if (submissions.length === 0) {
    return (
      <div className="flex flex-col items-center justify-center py-12 text-muted-foreground gap-2">
        <Inbox className="h-7 w-7 opacity-30" />
        <p className="text-sm">{emptyMessage ?? t('overview.noSubmissions')}</p>
      </div>
    );
  }

  return (
    <table className={`w-full ${textSize} ${className ?? ''}`}>
      <thead className={stickyHeader ? 'sticky top-0 z-10' : ''}>
        <tr
          className={cn(
            compact
              ? 'border-b bg-muted/40 text-xs font-medium text-muted-foreground'
              : TABLE_HEAD_ROW,
            stickyHeader && 'bg-muted/60 backdrop-blur-xs',
          )}
        >
          {selectable && (
            <th className={`w-10 ${px} ${py}`}>
              {/* A selection of a fixed size (a pair to compare) has no
                  select-all. */}
              {onToggleSelectVisible && (
                <SelectionCheckbox
                  checked={allVisibleSelected}
                  indeterminate={partiallyVisibleSelected}
                  disabled={submissions.length === 0}
                  onCheckedChange={(checked) =>
                    onToggleSelectVisible(
                      submissions.map((sub) => sub.id),
                      checked,
                    )
                  }
                  aria-label={t('submissions.selection.toggleVisible')}
                />
              )}
            </th>
          )}
          {expandable && <th className={`w-5 ${px} ${py}`} />}
          {cols.map((col) => (
            <th
              key={col.key}
              className={`whitespace-nowrap ${px} ${py} font-medium ${
                col.align === 'right' ? 'text-right' : 'text-left'
              } ${col.key === cols[cols.length - 1]?.key && !compact ? 'pr-4' : ''}`}
            >
              {t(COLUMN_HEADERS[col.key])}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {submissions.map((sub) => (
          <SubmissionRow
            key={sub.id}
            submission={sub}
            columns={cols}
            selectable={selectable}
            expandable={expandable}
            isExpanded={expandedId === sub.id}
            onToggle={() =>
              setExpandedId(expandedId === sub.id ? null : sub.id)
            }
            isSelected={!!selectedSubmissionIds?.has(sub.id)}
            onToggleSelection={(checked) =>
              onToggleSubmissionSelection?.(sub.id, checked)
            }
            problemLabel={problemLabel?.(sub.problem_id)}
            linkBuilder={linkBuilder}
            renderVerdict={renderVerdict}
            renderExpandedDetail={renderExpandedDetail}
            compact={compact}
            colSpan={colSpan}
            rowClassName={rowClassName?.(sub)}
          />
        ))}
      </tbody>
    </table>
  );
}

/** Columns for the full submissions page (includes problem title). */
SubmissionsTable.fullColumns = FULL_COLUMNS;

/** Columns for compact/panel view (no problem title). */
SubmissionsTable.compactColumns = DEFAULT_COLUMNS;

/** The full columns and the submitter, for a list of several people's rows. */
SubmissionsTable.peerColumns = PEER_COLUMNS;

function SubmissionRow({
  submission,
  columns,
  selectable,
  expandable,
  isExpanded,
  onToggle,
  isSelected,
  onToggleSelection,
  problemLabel,
  linkBuilder,
  renderVerdict,
  renderExpandedDetail,
  compact,
  colSpan,
  rowClassName,
}: {
  submission: SubmissionSummary;
  columns: SubmissionsTableColumn[];
  selectable: boolean;
  expandable: boolean;
  isExpanded: boolean;
  onToggle: () => void;
  isSelected: boolean;
  onToggleSelection?: (checked: boolean) => void;
  problemLabel?: string;
  linkBuilder?: (submission: SubmissionSummary) => string;
  renderVerdict?: (submission: SubmissionSummary) => React.ReactNode;
  renderExpandedDetail?: (
    submission: SubmissionSummary,
  ) => React.ReactNode | undefined;
  compact: boolean;
  colSpan: number;
  rowClassName?: string;
}) {
  const { t, lookup } = useTranslation();
  const languageName = useLanguageName();
  const scoringOf = useContestTypeScoring();
  const { onSubmissionClick } = useSubmissionNavigation();
  const { label: verdictLabel, variant: verdictVariant } = getVerdictBadge(
    submission,
    { t, lookup },
  );

  const px = compact ? 'px-2' : 'px-3';
  const py = 'py-1.5';
  const badgeSize = compact ? 'text-xs px-1.5 py-0 h-4' : 'text-xs';

  const cellRenderers: Record<
    SubmissionsTableColumn['key'],
    () => React.ReactNode
  > = {
    problem: () => (
      <td key="problem" className={`${px} ${py}`}>
        <div className="flex min-w-0 items-center gap-2">
          {problemLabel && (
            <span className="shrink-0 font-semibold">{problemLabel}</span>
          )}
          {/* One line on any screen; the full title on hover. */}
          <span
            className="max-w-48 truncate font-medium sm:max-w-56 2xl:max-w-xs"
            title={submission.problem_title}
          >
            {submission.problem_title}
          </span>
          {linkBuilder ? (
            <Link
              to={linkBuilder(submission)}
              onClick={(event) =>
                onSubmissionClick(event, linkBuilder(submission))
              }
              className="inline-flex items-center gap-0.5 text-xs font-mono text-primary hover:text-primary transition-colors group"
              title={t('submissions.viewDetails')}
            >
              #{submission.id}
              <ExternalLink className="h-2.5 w-2.5 opacity-0 group-hover:opacity-100 transition-opacity" />
            </Link>
          ) : (
            <span className="text-xs font-mono text-muted-foreground">
              #{submission.id}
            </span>
          )}
        </div>
      </td>
    ),
    user: () => (
      <td key="user" className={`${px} ${py}`}>
        <div className="flex min-w-0 max-w-64 items-baseline gap-1.5">
          <span className="truncate font-medium">
            {getUserDisplayName(submission)}
          </span>
          {getUserDisplayName(submission) !== submission.username && (
            <span className="shrink-0 text-xs text-muted-foreground">
              {submission.username}
            </span>
          )}
        </div>
      </td>
    ),
    verdict: () => {
      const customVerdict = renderVerdict?.(submission);
      const defaultVerdict = verdictLabel ? (
        <Badge variant={verdictVariant} className={badgeSize}>
          {verdictLabel}
        </Badge>
      ) : (
        <span className="text-muted-foreground">—</span>
      );
      return (
        <td key="verdict" className={`${px} ${py}`}>
          <span className="flex items-center gap-1.5">
            {customVerdict ?? defaultVerdict}
            {submission.target_worker_id ? (
              <span
                className="inline-flex items-center gap-0.5 text-xs font-mono text-primary bg-primary/10 px-1 py-0.5 rounded"
                title={t('submissions.pinnedTo', {
                  worker: submission.target_worker_id,
                })}
              >
                <Pin className="h-2.5 w-2.5" />
                {submission.target_worker_id}
              </span>
            ) : null}
            {/* Show #id next to verdict when there's no problem column */}
            {!columns.some((c) => c.key === 'problem') && (
              <>
                {linkBuilder ? (
                  <Link
                    to={linkBuilder(submission)}
                    onClick={(event) =>
                      onSubmissionClick(event, linkBuilder(submission))
                    }
                    className="inline-flex items-center gap-0.5 text-xs font-mono text-primary hover:text-primary transition-colors group"
                  >
                    #{submission.id}
                    <ExternalLink className="h-2.5 w-2.5 opacity-0 group-hover:opacity-100 transition-opacity" />
                  </Link>
                ) : (
                  <span className="text-xs font-mono text-muted-foreground">
                    #{submission.id}
                  </span>
                )}
              </>
            )}
          </span>
        </td>
      );
    },
    score: () => {
      const score = getSubmissionScoreDisplay(
        submission,
        submission.score,
        t,
        scoringOf(submission.contest_type),
      );
      return (
        <td
          key="score"
          className={`${px} ${py} font-mono text-right whitespace-nowrap tabular-nums`}
        >
          {score.kind === 'score' ? (
            score.value
          ) : (
            <span className="text-muted-foreground">—</span>
          )}
        </td>
      );
    },
    language: () => (
      <td
        key="language"
        className={`${px} ${py} font-mono text-muted-foreground whitespace-nowrap ${
          columns.find((c) => c.key === 'language')?.align === 'right'
            ? 'text-right'
            : ''
        }`}
      >
        {languageName(submission.language)}
      </td>
    ),
    time: () => (
      <td
        key="time"
        className={`${px} ${py} font-mono text-muted-foreground text-right whitespace-nowrap tabular-nums`}
      >
        {submission.time_used != null
          ? t('result.timeValue', { value: submission.time_used })
          : '—'}
      </td>
    ),
    memory: () => (
      <td
        key="memory"
        className={`${px} ${py} font-mono text-muted-foreground text-right whitespace-nowrap tabular-nums`}
      >
        {submission.memory_used != null
          ? formatKibibytes(submission.memory_used)
          : '—'}
      </td>
    ),
    submitted: () => (
      <td
        key="submitted"
        className={`${px} ${py} text-muted-foreground text-right whitespace-nowrap ${compact ? 'pr-3' : ''}`}
      >
        <Timestamp value={submission.created_at} format="relative" />
      </td>
    ),
  };

  return (
    <>
      <tr
        onClick={expandable ? onToggle : undefined}
        className={`border-b last:border-b-0 transition-colors duration-75 ${
          expandable ? 'cursor-pointer hover:bg-muted/30' : 'hover:bg-muted/20'
        } ${isExpanded ? 'bg-muted/20' : ''} ${rowClassName ?? ''}`}
      >
        {selectable && (
          <td className={`${px} ${py}`}>
            <SelectionCheckbox
              checked={isSelected}
              disabled={!onToggleSelection}
              onCheckedChange={(checked) => onToggleSelection?.(checked)}
              stopPropagation
              aria-label={t('submissions.selection.toggleSingle', {
                id: submission.id,
              })}
            />
          </td>
        )}
        {expandable && (
          <td className={`${px} ${py} text-muted-foreground`}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-expanded={isExpanded}
              aria-label={t('submissions.showResult', { id: submission.id })}
              onClick={(event) => {
                event.stopPropagation();
                onToggle();
              }}
              className="-m-1 h-6 w-6"
            >
              {isExpanded ? (
                <ChevronDown className={compact ? 'h-3.5 w-3.5' : 'h-4 w-4'} />
              ) : (
                <ChevronRight className={compact ? 'h-3.5 w-3.5' : 'h-4 w-4'} />
              )}
            </Button>
          </td>
        )}
        {columns.map((col) => cellRenderers[col.key]())}
      </tr>
      {expandable && isExpanded && (
        <tr>
          <td
            colSpan={colSpan}
            className={`${compact ? 'px-3 pb-3 pt-0.5' : 'px-4 pb-4 pt-1'} border-b`}
          >
            {renderExpandedDetail?.(submission) ?? (
              <ExpandedDetail submissionId={submission.id} />
            )}
          </td>
        </tr>
      )}
    </>
  );
}

function SelectionCheckbox({
  checked,
  indeterminate = false,
  disabled = false,
  onCheckedChange,
  'aria-label': ariaLabel,
  stopPropagation = false,
}: {
  checked: boolean;
  indeterminate?: boolean;
  disabled?: boolean;
  onCheckedChange?: (checked: boolean) => void;
  'aria-label': string;
  stopPropagation?: boolean;
}) {
  const showChecked = checked && !indeterminate;
  const showMixed = indeterminate;

  return (
    <Button
      type="button"
      variant="outline"
      size="icon"
      disabled={disabled}
      role="checkbox"
      aria-checked={indeterminate ? 'mixed' : checked}
      aria-label={ariaLabel}
      className={`h-5 w-5 p-0 ${
        showChecked || showMixed
          ? 'border-primary bg-primary-solid text-primary-solid-foreground hover:bg-primary-solid/90 hover:text-primary-solid-foreground'
          : 'border-input bg-background'
      }`}
      onClick={(e) => {
        if (stopPropagation) {
          e.stopPropagation();
        }
        const nextChecked = indeterminate ? true : !checked;
        onCheckedChange?.(nextChecked);
      }}
    >
      {showMixed ? (
        <Minus className="h-3 w-3" />
      ) : showChecked ? (
        <Check className="h-3 w-3" />
      ) : null}
    </Button>
  );
}

function ExpandedDetail({ submissionId }: { submissionId: number }) {
  // Follows a submission still being judged to its result.
  const query = useSubmissionDetail(submissionId);

  return (
    <QueryView
      query={query}
      loading={
        <div className="flex items-center justify-center py-4">
          <span className="h-4 w-4 rounded-full border-2 border-primary border-t-transparent animate-spin" />
        </div>
      }
    >
      {(submission) => <SubmissionResult submission={submission} />}
    </QueryView>
  );
}
