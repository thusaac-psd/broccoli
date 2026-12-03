import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';

import type { ProblemChoice } from '../hooks/use-problem-choices';
import type { ProblemFilter } from '../queue';

export type { ProblemChoice };

/** A small chip naming the problem a clarification is about. */
export function ProblemTag({
  problem,
  className,
}: {
  problem: ProblemChoice | undefined;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <span
      title={problem?.long ?? t('clarification.problem.general')}
      className={cn(
        'inline-flex max-w-[10rem] shrink-0 items-center truncate rounded px-1.5 py-0.5 text-[11px] font-semibold leading-none',
        problem
          ? 'bg-primary/10 text-primary'
          : 'bg-muted text-muted-foreground',
        className,
      )}
    >
      {problem?.short ?? t('clarification.problem.generalShort')}
    </span>
  );
}

const GENERAL = 'general';
const ALL = 'all';

/**
 * Picks which problem a message is about. `value` is a problem id, `null`
 * for the contest in general, or `undefined` while nothing is picked (when
 * the choice is required).
 */
export function ProblemPicker({
  choices,
  value,
  onChange,
  generalLabel,
  placeholder,
  id,
}: {
  choices: readonly ProblemChoice[];
  value: number | null | undefined;
  onChange: (value: number | null) => void;
  generalLabel: string;
  placeholder?: string;
  id?: string;
}) {
  return (
    <Select
      value={
        value === undefined ? '' : value === null ? GENERAL : String(value)
      }
      onValueChange={(v) => onChange(v === GENERAL ? null : Number(v))}
    >
      <SelectTrigger id={id} className="w-full">
        <SelectValue placeholder={placeholder} />
      </SelectTrigger>
      <SelectContent>
        {choices.map((c) => (
          <SelectItem key={c.id} value={String(c.id)}>
            {c.long}
          </SelectItem>
        ))}
        {choices.length > 0 && <SelectSeparator />}
        <SelectItem value={GENERAL}>{generalLabel}</SelectItem>
      </SelectContent>
    </Select>
  );
}

/** Narrows a list to one problem, the contest in general, or every problem. */
export function ProblemFilterSelect({
  choices,
  value,
  onChange,
  className,
}: {
  choices: readonly ProblemChoice[];
  value: ProblemFilter;
  onChange: (value: ProblemFilter) => void;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <Select
      value={typeof value === 'number' ? String(value) : value}
      onValueChange={(v) =>
        onChange(v === ALL || v === GENERAL ? v : Number(v))
      }
    >
      <SelectTrigger
        aria-label={t('clarification.problem.filter')}
        className={cn('h-9 w-full sm:w-44', className)}
      >
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem value={ALL}>{t('clarification.problem.all')}</SelectItem>
        <SelectItem value={GENERAL}>
          {t('clarification.problem.general')}
        </SelectItem>
        {choices.length > 0 && <SelectSeparator />}
        {choices.map((c) => (
          <SelectItem key={c.id} value={String(c.id)}>
            {c.long}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
