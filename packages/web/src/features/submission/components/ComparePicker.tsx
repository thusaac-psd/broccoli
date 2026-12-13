import { useLanguageName } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  getVerdictBadge,
  type SubmissionSummary,
} from '@broccoli/web-sdk/submission';
import {
  Badge,
  Button,
  Input,
  QueryView,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { History, Loader2 } from 'lucide-react';
import { useId, useState } from 'react';

import {
  parseSubmissionId,
  previousAttempt,
} from '@/features/submission/compare/compare-model';
import { useAttempts } from '@/features/submission/hooks/use-attempts';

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
 * Picks a submission to compare `base` with: its author's other attempts on
 * the same problem (the previous one first), or any submission by id.
 */
export function ComparePicker({ base, current, onPick }: ComparePickerProps) {
  const { t } = useTranslation();
  const idField = useId();
  const [typed, setTyped] = useState('');
  const typedId = parseSubmissionId(typed);
  const { query, attempts } = useAttempts({
    userId: base.userId,
    problemId: base.problemId,
    contestId: base.contestId,
  });
  const previous = query.isSuccess ? previousAttempt(attempts, base.id) : null;

  return (
    <div className="flex flex-col gap-3">
      <form
        className="flex flex-col gap-1.5"
        onSubmit={(event) => {
          event.preventDefault();
          if (typedId !== null) onPick(typedId);
        }}
      >
        <label htmlFor={idField} className="text-xs text-muted-foreground">
          {t('submissionCompare.picker.byId')}
        </label>
        <div className="flex gap-2">
          <Input
            id={idField}
            inputMode="numeric"
            autoComplete="off"
            placeholder={t('submissionCompare.picker.idPlaceholder')}
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
            className="h-8 min-w-0 flex-1 font-mono"
          />
          <Button
            type="submit"
            size="sm"
            className="h-8 shrink-0"
            disabled={typedId === null || typedId === base.id}
          >
            {t('submissionCompare.picker.open')}
          </Button>
        </div>
      </form>

      <div className="flex min-h-0 flex-col gap-1.5">
        <p className="text-xs text-muted-foreground [overflow-wrap:anywhere]">
          {t('submissionCompare.picker.attempts', {
            user: base.username,
            problem: base.problemTitle,
          })}
        </p>
        <QueryView
          query={query}
          failure={t('submissionCompare.picker.loadFailed')}
          loading={
            <div className="flex justify-center py-6">
              <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" />
            </div>
          }
        >
          {() => (
            <>
              <ul className="max-h-72 divide-y overflow-y-auto rounded-md border">
                {attempts.map((attempt) => (
                  <AttemptRow
                    key={attempt.id}
                    attempt={attempt}
                    isBase={attempt.id === base.id}
                    isPrevious={attempt.id === previous?.id}
                    shown={current.includes(attempt.id)}
                    onPick={() => onPick(attempt.id)}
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
          )}
        </QueryView>
      </div>
    </div>
  );
}

function AttemptRow({
  attempt,
  isBase,
  isPrevious,
  shown,
  onPick,
}: {
  attempt: SubmissionSummary;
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
        <span className="whitespace-nowrap text-xs text-muted-foreground">
          {languageName(attempt.language)}
        </span>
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
