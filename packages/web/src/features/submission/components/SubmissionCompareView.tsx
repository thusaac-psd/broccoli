import { useAuth } from '@broccoli/web-sdk/auth';
import {
  useIsMobile,
  useLanguageName,
  useQueryState,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { isStaff } from '@broccoli/web-sdk/permissions';
import {
  getVerdictBadge,
  SourceViewToggle,
  type Submission,
  submissionPhase,
  useSourceView,
  useSourceViewPreference,
} from '@broccoli/web-sdk/submission';
import { useTheme } from '@broccoli/web-sdk/theme';
import {
  Badge,
  Button,
  Popover,
  PopoverContent,
  PopoverTrigger,
  QueryErrorState,
  Skeleton,
  Timestamp,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn, formatKibibytes } from '@broccoli/web-sdk/utils';
import {
  ArrowDown,
  ArrowLeft,
  ArrowLeftRight,
  ArrowUp,
  ChevronLeft,
  ChevronRight,
  Columns2,
  FoldVertical,
  Loader2,
  Minus,
  Pilcrow,
  Plus,
  Rows2,
} from 'lucide-react';
import { Suspense, useCallback, useEffect, useMemo, useState } from 'react';
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router';

import { lazyImpl } from '@/components/lazy-impl';
import { Unauthorized } from '@/components/Unauthorized';
import {
  attemptNumbers,
  type ChangeCount,
  comparePath,
  pairFiles,
  parseSubmissionId,
  stepPair,
  submissionPath,
} from '@/features/submission/compare/compare-model';
import { useAttempts } from '@/features/submission/hooks/use-attempts';
import { useContestTypeScoring } from '@/features/submission/hooks/use-contest-type-scoring';
import { useSubmissionDetail } from '@/features/submission/hooks/use-submission-detail';
import { getSubmissionScoreDisplay } from '@/features/submission/utils/score-display';
import { monacoLanguage } from '@/features/submission/utils/source-language';

import { ComparePicker, type PickerBase } from './ComparePicker';
import type { DiffNavigator } from './SourceDiffEditor.impl';

// Monaco loads with the diff, not with the page.
const SourceDiffEditor = lazyImpl(
  () => import('./SourceDiffEditor.impl'),
  'SourceDiffEditor',
);

type Side = 'left' | 'right';

/**
 * Two submissions' source side by side or unified, for staff. The ids come
 * from `?a=` (left) and `?b=` (right); each side reads its submission through
 * the same endpoint and visibility rules as the submission's own page.
 */
export function SubmissionCompareView({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const { user, isLoading } = useAuth();
  const [searchParams] = useSearchParams();
  const a = parseSubmissionId(searchParams.get('a'));
  const b = parseSubmissionId(searchParams.get('b'));

  if (isLoading) {
    return (
      <div className="flex justify-center py-20">
        <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
      </div>
    );
  }
  if (!user || !isStaff(user.permissions)) return <Unauthorized />;

  return (
    <div className="flex min-w-0 flex-col gap-3">
      {(a === null || b === null || b === a) && (
        <BackLink contestId={contestId} />
      )}
      {a === null ? (
        <p className="rounded-lg border px-4 py-10 text-center text-sm text-muted-foreground">
          {t('submissionCompare.missing')}
        </p>
      ) : b === null || b === a ? (
        <PickSecond id={a} contestId={contestId} />
      ) : (
        <ComparePair key={`${a}-${b}`} a={a} b={b} contestId={contestId} />
      )}
    </div>
  );
}

function BackLink({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const location = useLocation();
  const fallback = contestId
    ? `/contests/${contestId}/submissions`
    : '/admin/submissions';
  return (
    <Link
      to={fallback}
      onClick={(event) => {
        // Back to wherever the comparison was opened from, when that is in
        // this tab's history.
        if (location.key !== 'default' && event.button === 0) {
          event.preventDefault();
          void navigate(-1);
        }
      }}
      className="inline-flex w-fit items-center gap-1.5 text-sm text-muted-foreground transition-colors hover:text-foreground"
    >
      <ArrowLeft className="h-4 w-4" />
      {t('submissionCompare.back')}
    </Link>
  );
}

/** Only one id given: show it and pick the other. */
function PickSecond({ id, contestId }: { id: number; contestId?: number }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const detail = useQueryState(useSubmissionDetail(id));
  return (
    <div className="flex flex-col gap-3">
      <SideHeader side="left" id={id} detail={detail} contestId={contestId} />
      {detail.status === 'data' && (
        <div className="max-w-2xl rounded-lg border p-3">
          <p className="mb-3 text-sm font-semibold">
            {t('submissionCompare.picker.title', { id })}
          </p>
          <ComparePicker
            base={pickerBase(detail.data)}
            current={[id]}
            onPick={(other) =>
              void navigate(
                comparePath(
                  Math.min(id, other),
                  Math.max(id, other),
                  contestId,
                ),
                { replace: true },
              )
            }
          />
        </div>
      )}
    </div>
  );
}

function pickerBase(submission: Submission): PickerBase {
  return {
    id: submission.id,
    userId: submission.user_id,
    username: submission.username,
    problemId: submission.problem_id,
    problemTitle: submission.problem_title,
    contestId: submission.contest_id,
  };
}

type Layout = 'split' | 'unified';

interface ComparePrefs {
  layout: Layout;
  collapse: boolean;
  ignoreWhitespace: boolean;
}

const PREFS_KEY = 'broccoli-submission-compare';
const DEFAULT_PREFS: ComparePrefs = {
  layout: 'split',
  collapse: true,
  ignoreWhitespace: false,
};

/** The view's toggles, kept in this browser across comparisons. */
function useComparePrefs() {
  const [prefs, setPrefs] = useState<ComparePrefs>(() => {
    try {
      const stored: unknown = JSON.parse(
        localStorage.getItem(PREFS_KEY) ?? 'null',
      );
      if (typeof stored !== 'object' || stored === null) return DEFAULT_PREFS;
      const s = stored as Partial<Record<keyof ComparePrefs, unknown>>;
      return {
        layout: s.layout === 'unified' ? 'unified' : 'split',
        collapse: s.collapse !== false,
        ignoreWhitespace: s.ignoreWhitespace === true,
      };
    } catch {
      // A preference this browser cannot read starts from the defaults.
      return DEFAULT_PREFS;
    }
  });
  const update = useCallback((patch: Partial<ComparePrefs>) => {
    setPrefs((prev) => {
      const next = { ...prev, ...patch };
      try {
        localStorage.setItem(PREFS_KEY, JSON.stringify(next));
      } catch {
        // Storage may be full or off; the toggle still applies to this page.
      }
      return next;
    });
  }, []);
  return [prefs, update] as const;
}

function ComparePair({
  a,
  b,
  contestId,
}: {
  a: number;
  b: number;
  contestId?: number;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const isMobile = useIsMobile();
  const { theme } = useTheme();
  const left = useQueryState(useSubmissionDetail(a));
  const right = useQueryState(useSubmissionDetail(b));
  const [prefs, setPrefs] = useComparePrefs();
  const [fileIndex, setFileIndex] = useState(0);
  const [count, setCount] = useState<ChangeCount | null>(null);
  const [navigator, setNavigator] = useState<DiffNavigator | null>(null);

  const leftData = left.status === 'data' ? left.data : null;
  const rightData = right.status === 'data' ? right.data : null;
  const files = useMemo(
    () =>
      leftData && rightData ? pairFiles(leftData.files, rightData.files) : [],
    [leftData, rightData],
  );
  const file = files[Math.min(fileIndex, files.length - 1)];
  // Both sides formatted alike (or with macros expanded), so a program
  // squeezed onto one line diffs line by line against a readable one.
  const [sourceView, setSourceView] = useSourceViewPreference();
  const leftLanguage = leftData?.language ?? '';
  const rightLanguage = rightData?.language ?? '';
  const leftShown = useSourceView(file?.left ?? '', leftLanguage, sourceView);
  const rightShown = useSourceView(
    file?.right ?? '',
    rightLanguage,
    sourceView,
  );
  const shownFailed =
    (file?.left != null && leftShown.failed) ||
    (file?.right != null && rightShown.failed);

  // Stepping through attempts needs both sides to be one person's work on
  // one problem.
  const sameAttempts =
    leftData &&
    rightData &&
    leftData.user_id === rightData.user_id &&
    leftData.problem_id === rightData.problem_id
      ? {
          userId: leftData.user_id,
          problemId: leftData.problem_id,
          contestId: leftData.contest_id,
        }
      : null;
  const attempts = useAttempts(sameAttempts);
  // Stepping across every attempt needs them all loaded.
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = attempts.query;
  useEffect(() => {
    if (hasNextPage && !isFetchingNextPage) void fetchNextPage();
  }, [hasNextPage, isFetchingNextPage, fetchNextPage]);
  const attemptsReady = attempts.query.isSuccess && !hasNextPage;
  const older = attemptsReady ? stepPair(attempts.attempts, a, b, -1) : null;
  const newer = attemptsReady ? stepPair(attempts.attempts, a, b, 1) : null;
  const numbers = attemptsReady
    ? attemptNumbers(attempts.attempts, a, b)
    : null;

  // Stepping between pairs replaces the entry, so Back (and the browser's)
  // leaves the comparison for the page it was opened from.
  const go = (x: number, y: number) =>
    void navigate(comparePath(x, y, contestId), { replace: true });
  const maxHeight = useDiffMaxHeight();
  const sideBySide = !isMobile && prefs.layout === 'split';
  const identical = count !== null && count.hunks === 0;

  return (
    <>
      <div className="flex items-center justify-between gap-3">
        <BackLink contestId={contestId} />
        {sameAttempts && (older || newer || numbers) && (
          <div className="flex items-center gap-0.5">
            <IconButton
              label={t('submissionCompare.stepOlder')}
              disabled={!older}
              onClick={() => older && go(older[0], older[1])}
            >
              <ChevronLeft className="h-4 w-4" />
            </IconButton>
            {numbers && (
              <WithTooltip
                content={t('submissionCompare.attemptPair', numbers)}
              >
                <span
                  tabIndex={0}
                  aria-label={t('submissionCompare.attemptPair', numbers)}
                  className="rounded-sm px-1 text-xs tabular-nums text-muted-foreground"
                >
                  {t('submissionCompare.attemptPairShort', {
                    pair:
                      numbers.right === numbers.left + 1
                        ? `${numbers.left}–${numbers.right}`
                        : `${numbers.left}, ${numbers.right}`,
                    total: numbers.total,
                  })}
                </span>
              </WithTooltip>
            )}
            <IconButton
              label={t('submissionCompare.stepNewer')}
              disabled={!newer}
              onClick={() => newer && go(newer[0], newer[1])}
            >
              <ChevronRight className="h-4 w-4" />
            </IconButton>
          </div>
        )}
      </div>
      <div className="grid gap-3 md:grid-cols-2">
        <SideHeader
          side="left"
          id={a}
          detail={left}
          contestId={contestId}
          other={b}
          onChange={(id) => go(id, b)}
        />
        <SideHeader
          side="right"
          id={b}
          detail={right}
          contestId={contestId}
          other={a}
          onChange={(id) => go(a, id)}
        />
      </div>

      <div className="overflow-hidden rounded-lg border">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b bg-muted/40 px-2 py-1.5">
          <ChangeSummary
            count={count}
            loading={!leftData || !rightData}
            identical={identical}
          />
          <div className="ml-auto flex flex-wrap items-center gap-1.5">
            {shownFailed && (
              <span className="text-xs text-muted-foreground">
                {t('sourceView.failed')}
              </span>
            )}
            {leftData && rightData && (
              <SourceViewToggle
                languages={[leftLanguage, rightLanguage]}
                value={sourceView}
                onChange={setSourceView}
                busy={!leftShown.ready || !rightShown.ready}
              />
            )}
            {!isMobile && (
              <div
                role="group"
                aria-label={t('submissionCompare.layout')}
                className="inline-flex rounded-md border bg-background p-0.5"
              >
                <LayoutButton
                  pressed={prefs.layout === 'split'}
                  onClick={() => setPrefs({ layout: 'split' })}
                  icon={<Columns2 className="h-3.5 w-3.5" aria-hidden />}
                  label={t('submissionCompare.split')}
                />
                <LayoutButton
                  pressed={prefs.layout === 'unified'}
                  onClick={() => setPrefs({ layout: 'unified' })}
                  icon={<Rows2 className="h-3.5 w-3.5" aria-hidden />}
                  label={t('submissionCompare.unified')}
                />
              </div>
            )}
            <ToggleButton
              pressed={prefs.collapse}
              onClick={() => setPrefs({ collapse: !prefs.collapse })}
              icon={<FoldVertical className="h-3.5 w-3.5" aria-hidden />}
              label={t('submissionCompare.collapse')}
            />
            <ToggleButton
              pressed={prefs.ignoreWhitespace}
              onClick={() =>
                setPrefs({ ignoreWhitespace: !prefs.ignoreWhitespace })
              }
              icon={<Pilcrow className="h-3.5 w-3.5" aria-hidden />}
              label={t('submissionCompare.ignoreWhitespace')}
            />
            <div className="inline-flex items-center gap-0.5">
              <IconButton
                label={t('submissionCompare.previousChange')}
                disabled={!navigator || identical}
                onClick={() => navigator?.previous()}
              >
                <ArrowUp className="h-4 w-4" />
              </IconButton>
              <IconButton
                label={t('submissionCompare.nextChange')}
                disabled={!navigator || identical}
                onClick={() => navigator?.next()}
              >
                <ArrowDown className="h-4 w-4" />
              </IconButton>
              <IconButton
                label={t('submissionCompare.swap')}
                onClick={() => go(b, a)}
              >
                <ArrowLeftRight className="h-4 w-4" />
              </IconButton>
            </div>
          </div>
        </div>

        {files.length > 1 && (
          <div
            role="tablist"
            aria-label={t('submissionCompare.files')}
            className="flex overflow-x-auto border-b bg-muted/20"
          >
            {files.map((f, i) => (
              <button
                key={f.filename}
                type="button"
                role="tab"
                aria-selected={f === file}
                onClick={() => {
                  setFileIndex(i);
                  setCount(null);
                }}
                className={cn(
                  'shrink-0 whitespace-nowrap border-b-2 px-3 py-1.5 font-mono text-xs transition-colors',
                  f === file
                    ? 'border-primary bg-background text-foreground'
                    : 'border-transparent text-muted-foreground hover:text-foreground',
                )}
              >
                {f.filename}
                {f.left === null && (
                  <span className="ml-1.5 font-sans text-emerald-600 dark:text-emerald-400">
                    {t('submissionCompare.fileAdded')}
                  </span>
                )}
                {f.right === null && (
                  <span className="ml-1.5 font-sans text-red-600 dark:text-red-400">
                    {t('submissionCompare.fileRemoved')}
                  </span>
                )}
              </button>
            ))}
          </div>
        )}

        <div>
          {left.status === 'error' || right.status === 'error' ? (
            <p className="px-4 py-16 text-center text-sm text-muted-foreground">
              {t('submissionCompare.sideFailed')}
            </p>
          ) : leftData && rightData && file ? (
            <Suspense
              fallback={<Skeleton className="h-60 w-full rounded-none" />}
            >
              <SourceDiffEditor
                fileKey={file.filename}
                original={file.left === null ? '' : leftShown.view.text}
                modified={file.right === null ? '' : rightShown.view.text}
                originalLanguage={monacoLanguage(leftData.language)}
                modifiedLanguage={monacoLanguage(rightData.language)}
                sideBySide={sideBySide}
                ignoreWhitespace={prefs.ignoreWhitespace}
                collapseUnchanged={prefs.collapse}
                dark={theme === 'dark'}
                maxHeight={maxHeight}
                onChanges={setCount}
                onNavigator={setNavigator}
              />
            </Suspense>
          ) : leftData && rightData ? (
            <p className="px-4 py-16 text-center text-sm text-muted-foreground">
              {t('submissionCompare.noFiles')}
            </p>
          ) : (
            <Skeleton className="h-60 w-full rounded-none" />
          )}
        </div>
      </div>
    </>
  );
}

/**
 * The tallest the diff may grow: most of the window, leaving the headers and
 * toolbar above it in view. A shorter diff takes only the height it needs.
 */
function useDiffMaxHeight(): number {
  const read = () => Math.max(320, window.innerHeight - 240);
  const [height, setHeight] = useState(read);
  useEffect(() => {
    const onResize = () => setHeight(read());
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, []);
  return height;
}

function ChangeSummary({
  count,
  loading,
  identical,
}: {
  count: ChangeCount | null;
  loading: boolean;
  identical: boolean;
}) {
  const { t } = useTranslation();
  if (loading || count === null) {
    return (
      <span className="px-1 text-xs text-muted-foreground">
        {t('submissionCompare.computing')}
      </span>
    );
  }
  if (identical) {
    return (
      <span className="px-1 text-xs font-medium text-foreground">
        {t('submissionCompare.identical')}
      </span>
    );
  }
  return (
    <span className="flex items-center gap-2 px-1 text-xs tabular-nums">
      <span className="font-semibold text-emerald-600 dark:text-emerald-400">
        {t('submissionCompare.added', { count: count.added })}
      </span>
      <span className="font-semibold text-red-600 dark:text-red-400">
        {t('submissionCompare.removed', { count: count.removed })}
      </span>
      <span className="text-muted-foreground">
        {t('submissionCompare.hunks', { count: count.hunks })}
      </span>
    </span>
  );
}

function LayoutButton({
  pressed,
  onClick,
  icon,
  label,
}: {
  pressed: boolean;
  onClick: () => void;
  icon: React.ReactNode;
  label: string;
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={cn(
        'inline-flex items-center gap-1.5 whitespace-nowrap rounded-sm px-2 py-1 text-xs font-medium transition-colors',
        pressed
          ? 'bg-primary-solid text-primary-solid-foreground'
          : 'text-muted-foreground hover:text-foreground',
      )}
    >
      {icon}
      {label}
    </button>
  );
}

function ToggleButton({
  pressed,
  onClick,
  icon,
  label,
}: {
  pressed: boolean;
  onClick: () => void;
  icon: React.ReactNode;
  label: string;
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={cn(
        'inline-flex h-7 items-center gap-1.5 whitespace-nowrap rounded-md border px-2 text-xs font-medium transition-colors',
        pressed
          ? 'border-primary/40 bg-primary/10 text-foreground'
          : 'bg-background text-muted-foreground hover:text-foreground',
      )}
    >
      {icon}
      {label}
    </button>
  );
}

function IconButton({
  label,
  disabled,
  onClick,
  children,
}: {
  label: string;
  disabled?: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <WithTooltip content={label}>
      {/* A disabled button takes no pointer events, so the tooltip hangs on
          a wrapper that still does. */}
      <span className="inline-flex">
        <Button
          variant="ghost"
          size="sm"
          className="h-7 w-7 p-0"
          aria-label={label}
          disabled={disabled}
          onClick={onClick}
        >
          {children}
        </Button>
      </span>
    </WithTooltip>
  );
}

function SideHeader({
  side,
  id,
  detail,
  contestId,
  other,
  onChange,
}: {
  side: Side;
  id: number;
  detail: ReturnType<typeof useQueryState<Submission>>;
  contestId?: number;
  /** The submission on the other side, which the picker does not offer. */
  other?: number;
  onChange?: (id: number) => void;
}) {
  const { t, lookup } = useTranslation();
  const languageName = useLanguageName();
  const scoringOf = useContestTypeScoring();
  const [open, setOpen] = useState(false);
  const submission = detail.status === 'data' ? detail.data : null;

  const stripe =
    side === 'left'
      ? 'border-l-red-500/70 dark:border-l-red-400/70'
      : 'border-l-emerald-500/70 dark:border-l-emerald-400/70';

  const change = onChange && submission && (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          variant="outline"
          size="sm"
          className="h-7 shrink-0 px-2 text-xs"
        >
          {t('submissionCompare.change')}
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        className="w-[min(34rem,calc(100vw-1.5rem))] p-3"
      >
        <p className="mb-3 text-sm font-semibold">
          {t('submissionCompare.picker.replace', { id })}
        </p>
        {open && (
          <ComparePicker
            base={pickerBase(submission)}
            current={other === undefined ? [id] : [id, other]}
            onPick={(next) => {
              setOpen(false);
              onChange(next);
            }}
          />
        )}
      </PopoverContent>
    </Popover>
  );

  const sideLabel =
    side === 'left'
      ? t('submissionCompare.leftSide')
      : t('submissionCompare.rightSide');

  if (!submission) {
    return (
      <section
        aria-label={sideLabel}
        className={cn('rounded-lg border border-l-4 px-3 py-2', stripe)}
      >
        {detail.status === 'error' ? (
          <QueryErrorState
            className="py-3"
            state={detail}
            notFound={t('submissionCompare.notFound', { id })}
            failure={t('submissionCompare.loadFailed', { id })}
          />
        ) : (
          <div className="space-y-2 py-1">
            <Skeleton className="h-5 w-40" />
            <Skeleton className="h-4 w-64 max-w-full" />
          </div>
        )}
      </section>
    );
  }

  const result = submission.result;
  const { label: verdictLabel, variant } = getVerdictBadge(
    {
      verdict: result?.verdict,
      status: submission.status,
      withheld: submission.withheld,
      parked_by: submission.parked_by,
    },
    { t, lookup },
  );
  const score = getSubmissionScoreDisplay(
    submission,
    result?.score,
    t,
    scoringOf(submission.contest_type),
  );
  const problemLink = contestId
    ? `/contests/${contestId}/problems/${submission.problem_id}`
    : `/problems/${submission.problem_id}`;

  return (
    <section
      aria-label={sideLabel}
      className={cn('min-w-0 rounded-lg border border-l-4 px-3 py-2', stripe)}
    >
      <div className="flex flex-wrap items-center gap-2">
        {side === 'left' ? (
          <Minus
            aria-hidden
            className="h-4 w-4 text-red-600 dark:text-red-400"
          />
        ) : (
          <Plus
            aria-hidden
            className="h-4 w-4 text-emerald-600 dark:text-emerald-400"
          />
        )}
        <Link
          to={submissionPath(submission.id, contestId)}
          className="font-mono text-base font-bold tabular-nums hover:text-primary hover:underline"
          title={t('submissionCompare.openSubmission')}
        >
          #{submission.id}
        </Link>
        <Badge variant={variant} className="shrink-0">
          {submissionPhase(submission) === 'judging' && (
            <Loader2 className="mr-1 h-3 w-3 animate-spin" />
          )}
          {verdictLabel}
        </Badge>
        {score.kind === 'score' && (
          <span className="font-mono text-sm font-semibold tabular-nums">
            {t('submissionCompare.score', { value: score.value })}
          </span>
        )}
        <span className="ml-auto">{change}</span>
      </div>
      <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-muted-foreground">
        <span className="font-medium text-foreground [overflow-wrap:anywhere]">
          {submission.username}
        </span>
        <Link
          to={problemLink}
          className="[overflow-wrap:anywhere] hover:text-primary hover:underline"
        >
          {submission.problem_title}
        </Link>
        <span>{languageName(submission.language)}</span>
        <Timestamp value={submission.created_at} format="dateTime" />
        {result?.time_used != null && (
          <span className="font-mono tabular-nums">
            {t('result.timeValue', { value: result.time_used })}
          </span>
        )}
        {result?.memory_used != null && (
          <span className="font-mono tabular-nums">
            {formatKibibytes(result.memory_used)}
          </span>
        )}
      </div>
    </section>
  );
}
