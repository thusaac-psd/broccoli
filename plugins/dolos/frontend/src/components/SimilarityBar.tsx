import { cn } from '@broccoli/web-sdk/utils';

import { percent, tone } from '../lib/format';

const BAR = {
  high: 'bg-red-500',
  flagged: 'bg-amber-500',
  low: 'bg-muted-foreground/40',
} as const;

const TEXT = {
  high: 'text-red-700 dark:text-red-400',
  flagged: 'text-amber-700 dark:text-amber-400',
  low: 'text-muted-foreground',
} as const;

export function SimilarityBar({
  similarity,
  flagThreshold,
  className,
}: {
  similarity: number;
  flagThreshold: number;
  className?: string;
}) {
  const level = tone(similarity, flagThreshold);
  const value = percent(similarity);
  return (
    <span className={cn('inline-flex items-center gap-2', className)}>
      {/* On a phone the number alone keeps the pairs table's similarity
          column on screen. */}
      <span
        aria-hidden
        className="relative h-1.5 w-16 overflow-hidden rounded-full bg-muted max-sm:hidden"
      >
        <span
          className={cn('absolute inset-y-0 left-0 rounded-full', BAR[level])}
          style={{ width: `${value}%` }}
        />
      </span>
      <span className={cn('tabular-nums text-sm font-semibold', TEXT[level])}>
        {value}%
      </span>
    </span>
  );
}
