import { useDebouncedValue, useLanguageName } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  getVerdictBadge,
  getVerdictFilterLabel,
  type SubmissionSummary,
  toVerdictParam,
  VERDICT_FILTER_OPTIONS,
  type VerdictFilterValue,
} from '@broccoli/web-sdk/submission';
import {
  Badge,
  Button,
  FilterDropdown,
  Input,
  QueryView,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { CircleCheck, History, Loader2, Search } from 'lucide-react';
import { useId, useMemo, useState } from 'react';

import {
  parseSubmissionId,
  previousAttempt,
} from '@/features/submission/compare/compare-model';
import {
  useAttempts,
  useSubmissionPages,
} from '@/features/submission/hooks/use-attempts';

/** The submission the picker finds a partner for. */
export interface PickerBase {
  id: number;
  userId: number;
  username: string;
  problemId: number;
  problemTitle: string;
  contestId?: number | null;
}

interface ComparePickerProps {
  base: PickerBase;
  /** Ids shown as already on the page and not offered. */
  current: readonly number[];
  onPick: (id: number) => void;
}

/**
 * Picks a submission to compare `base` with. With nothing typed it lists its
 * author's other attempts on the same problem (the previous one first).
 * Typing searches the contest's (or the platform's) submissions by
 * contestant or problem, on this problem or on all of them; a typed id
 * offers that submission directly.
 */
export function ComparePicker({ base, current, onPick }: ComparePickerProps) {
  const { t } = useTranslation();
  const searchField = useId();
  const [typed, setTyped] = useState('');
  const [sameProblem, setSameProblem] = useState(true);
  const [verdict, setVerdict] = useState<VerdictFilterValue>('all');
  const typedId = parseSubmissionId(typed);
  const text = useDebouncedValue(typed.trim(), 300);
  const textSearch = text !== '' && parseSubmissionId(text) === null;
  // A verdict alone searches too: every submission with it.
  const searching = textSearch || verdict !== 'all';
  const verdictOptions = useMemo(
    () =>
      VERDICT_FILTER_OPTIONS.map((v) => ({
        value: v,
        label: getVerdictFilterLabel(v, t),
      })),
    [t],
  );

  const attempts = useAttempts({
    userId: base.userId,
    problemId: base.problemId,
    contestId: base.contestId,
  });
  const found = useSubmissionPages(
    'compare-search',
    searching
      ? {
          contestId: base.contestId,
          problemId: sameProblem ? base.problemId : null,
          q: textSearch ? text : null,
          verdict: toVerdictParam(verdict),
        }
      : null,
  );
  const previous = attempts.query.isSuccess
    ? previousAttempt(attempts.attempts, base.id)
    : null;
  const { query, submissions } = searching
    ? found
    : { query: attempts.query, submissions: attempts.attempts };

  return (
    <div className="flex flex-col gap-2">
      <form
        className="flex gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (typedId !== null && typedId !== base.id) onPick(typedId);
        }}
      >
        <div className="relative min-w-0 flex-1">
          <Search
            aria-hidden
            className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            id={searchField}
            aria-label={t('submissionCompare.picker.search')}
            autoComplete="off"
            autoFocus
            placeholder={t('submissionCompare.picker.searchPlaceholder')}
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
            className="h-9 pl-8"
          />
        </div>
        <FilterDropdown
          icon={<CircleCheck className="h-4 w-4" />}
          value={verdict}
          options={verdictOptions}
          onChange={(next) => setVerdict(next as VerdictFilterValue)}
          className="w-auto max-w-[11rem] shrink-0"
        />
        {typedId !== null && (
          <Button
            type="submit"
            size="sm"
            className="h-9 shrink-0 font-mono tabular-nums"
            disabled={typedId === base.id}
          >
            {t('submissionCompare.picker.openId', { id: typedId })}
          </Button>
        )}
      </form>

      <div className="flex items-center justify-between gap-2">
        <p className="min-w-0 truncate text-xs text-muted-foreground">
          {searching
            ? t('submissionCompare.picker.results')
            : t('submissionCompare.picker.attempts', {
                user: base.username,
                problem: base.problemTitle,
              })}
        </p>
        {searching && (
          <div
            role="group"
            aria-label={t('submissionCompare.picker.scope')}
            className="inline-flex shrink-0 rounded-md border p-0.5"
          >
            {([true, false] as const).map((value) => (
              <button
                key={String(value)}
                type="button"
                aria-pressed={sameProblem === value}
                onClick={() => setSameProblem(value)}
                className={cn(
                  'rounded-sm px-2 py-0.5 text-xs transition-colors',
                  sameProblem === value
                    ? 'bg-muted font-medium text-foreground'
                    : 'text-muted-foreground hover:text-foreground',
                )}
              >
                {value
                  ? t('submissionCompare.picker.thisProblem')
                  : t('submissionCompare.picker.allProblems')}
              </button>
            ))}
          </div>
        )}
      </div>

      <QueryView
        query={query}
        failure={t('submissionCompare.picker.loadFailed')}
        loading={
          <div className="flex justify-center py-6">
            <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" />
          </div>
        }
      >
        {() =>
          submissions.length === 0 ? (
            <p className="rounded-md border px-3 py-6 text-center text-xs text-muted-foreground">
              {t('submissionCompare.picker.noResults')}
            </p>
          ) : (
            <>
              <ul className="max-h-72 divide-y overflow-y-auto rounded-md border">
                {submissions.map((submission) => (
                  <AttemptRow
                    key={submission.id}
                    attempt={submission}
                    // Search results come from anyone, on any problem.
                    showOwner={searching}
                    isBase={submission.id === base.id}
                    isPrevious={!searching && submission.id === previous?.id}
                    shown={current.includes(submission.id)}
                    onPick={() => onPick(submission.id)}
                  />
                ))}
              </ul>
              {query.hasNextPage && (
                <Button
                  variant="ghost"
                  size="sm"
                  className="h-8 self-start"
                  disabled={query.isFetchingNextPage}
                  onClick={() => void query.fetchNextPage()}
                >
                  {query.isFetchingNextPage ? (
                    <Loader2 className="mr-1 h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <History className="mr-1 h-3.5 w-3.5" />
                  )}
                  {t('submissionCompare.picker.older')}
                </Button>
              )}
            </>
          )
        }
      </QueryView>
    </div>
  );
}

function AttemptRow({
  attempt,
  showOwner,
  isBase,
  isPrevious,
  shown,
  onPick,
}: {
  attempt: SubmissionSummary;
  showOwner: boolean;
  isBase: boolean;
  isPrevious: boolean;
  shown: boolean;
  onPick: () => void;
}) {
  const { t, lookup } = useTranslation();
  const languageName = useLanguageName();
  const { label, variant } = getVerdictBadge(
    {
      verdict: attempt.verdict,
      status: attempt.status,
      withheld: attempt.withheld,
      parked_by: attempt.parked_by,
    },
    { t, lookup },
  );
  const disabled = isBase || shown;
  return (
    <li>
      <button
        type="button"
        disabled={disabled}
        onClick={onPick}
        className={cn(
          'flex w-full flex-wrap items-center gap-x-2 gap-y-1 px-3 py-2 text-left text-sm transition-colors',
          disabled ? 'cursor-default bg-muted/40' : 'hover:bg-muted',
          isPrevious && !disabled && 'bg-primary/5',
        )}
      >
        <span className="w-14 shrink-0 font-mono text-xs tabular-nums text-muted-foreground">
          #{attempt.id}
        </span>
        <Badge variant={variant} className="shrink-0 text-2xs">
          {label}
        </Badge>
        {showOwner ? (
          <span className="min-w-0 truncate text-xs">
            <span className="font-medium">{attempt.username}</span>
            <span className="text-muted-foreground">
              {' · '}
              {attempt.problem_title}
            </span>
          </span>
        ) : (
          <span className="whitespace-nowrap text-xs text-muted-foreground">
            {languageName(attempt.language)}
          </span>
        )}
        <span className="ml-auto flex items-center gap-2 whitespace-nowrap">
          {isBase ? (
            <span className="text-xs font-medium text-foreground">
              {t('submissionCompare.picker.thisOne')}
            </span>
          ) : shown ? (
            <span className="text-xs text-muted-foreground">
              {t('submissionCompare.picker.shown')}
            </span>
          ) : isPrevious ? (
            <span className="text-xs font-medium text-primary">
              {t('submissionCompare.picker.previous')}
            </span>
          ) : null}
          <span className="text-xs tabular-nums text-muted-foreground">
            <Timestamp value={attempt.created_at} format="relative" />
          </span>
        </span>
      </button>
    </li>
  );
}
