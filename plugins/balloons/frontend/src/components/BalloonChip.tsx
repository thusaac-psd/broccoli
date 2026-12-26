import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { Star } from 'lucide-react';

import { inkOn, paletteKey } from '../lib/palette';
import type { Problem } from '../types';

/** What a problem's balloon is called: its own name, the palette's, or none. */
export function useColorName() {
  const { t } = useTranslation();
  return (problem: Pick<Problem, 'color' | 'color_name'>): string | null => {
    if (problem.color_name) return problem.color_name;
    const key = paletteKey(problem.color);
    return key ? t(key) : null;
  };
}

interface BalloonDotProps {
  problem: Problem;
  size?: 'sm' | 'md';
  /** The team solved the problem before anyone else: a star on the balloon. */
  first?: boolean;
}

/**
 * A problem's balloon: its color, with the problem label on it, so two
 * problems sharing a color still read apart. A problem with no color yet is
 * a dashed outline.
 */
export function BalloonDot({
  problem,
  size = 'md',
  first = false,
}: BalloonDotProps) {
  const colorName = useColorName();
  const { t } = useTranslation();
  const color = problem.color;
  const name = colorName(problem);
  // A problem removed from the contest has no label left.
  const called = problem.label || problem.title;
  const label = name
    ? t('balloons.dot.label', { label: called, color: name })
    : t('balloons.dot.labelNoColor', { label: called });
  return (
    <span className="relative inline-flex shrink-0">
      <span
        role="img"
        aria-label={label}
        title={name ?? undefined}
        className={cn(
          'inline-flex items-center justify-center rounded-full text-xs font-bold leading-none',
          size === 'sm' && 'h-4 w-4',
          size === 'md' && 'h-7 w-7',
          color
            ? 'border border-foreground/25'
            : 'border-2 border-dashed border-muted-foreground/50 text-muted-foreground',
        )}
        style={
          color ? { backgroundColor: color, color: inkOn(color) } : undefined
        }
      >
        {problem.label}
      </span>
      {first && (
        <Star
          role="img"
          className="absolute -right-1 -top-1 h-3.5 w-3.5 fill-amber-400 text-amber-600"
          aria-label={t('balloons.row.firstSolve', { label: problem.label })}
        />
      )}
    </span>
  );
}
