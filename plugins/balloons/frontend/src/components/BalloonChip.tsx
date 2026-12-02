import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';

import { isLight, paletteKey } from '../lib/palette';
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
  size?: 'sm' | 'md' | 'lg';
  className?: string;
}

/**
 * A problem's balloon: its color, with the problem label on it, so two
 * problems sharing a color still read apart. A problem with no color yet is
 * a dashed outline.
 */
export function BalloonDot({
  problem,
  size = 'md',
  className,
}: BalloonDotProps) {
  const colorName = useColorName();
  const { t } = useTranslation();
  const color = problem.color;
  const light = color ? isLight(color) : true;
  const name = colorName(problem);
  return (
    <span
      role="img"
      aria-label={
        name
          ? t('balloons.dot.label', { label: problem.label, color: name })
          : t('balloons.dot.labelNoColor', { label: problem.label })
      }
      title={name ?? undefined}
      className={cn(
        'inline-flex shrink-0 items-center justify-center rounded-full font-bold leading-none',
        size === 'sm' && 'h-4 w-4 text-[9px]',
        size === 'md' && 'h-8 w-8 text-sm',
        size === 'lg' && 'h-11 w-11 text-lg',
        !color &&
          'border-2 border-dashed border-muted-foreground/50 text-muted-foreground',
        color && light && 'border border-foreground/25 text-neutral-900',
        color && !light && 'text-white',
        className,
      )}
      style={color ? { backgroundColor: color } : undefined}
    >
      {problem.label}
    </span>
  );
}
