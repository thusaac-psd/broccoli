import type { ReactNode } from 'react';

import { cn } from '@/utils';

/** One choice of `ChoiceCards`. */
export interface ChoiceCard<T extends string> {
  value: T;
  title: ReactNode;
  /** What choosing it means, under the title. */
  description?: ReactNode;
  /** A short tag at the foot of the card: a formula, an icon. */
  tag?: ReactNode;
  /** A short note at the foot of the card, after the tag: a date, a count. */
  note?: ReactNode;
  disabled?: boolean;
}

/**
 * A choice among a few options that each need a sentence to explain: one
 * card per option, side by side on a wide screen and stacked on a phone.
 * The chosen card is outlined; `unsetValue` marks, with a dashed outline,
 * the option in effect while none is chosen (an inherited or default one).
 */
export function ChoiceCards<T extends string>({
  options,
  value,
  unsetValue,
  onChange,
  columns = 3,
  ...label
}: {
  options: readonly ChoiceCard<T>[];
  /** The chosen option; `undefined` while none is chosen. */
  value: T | undefined;
  unsetValue?: T;
  onChange: (value: T) => void;
  /** How many cards share a row on a wide screen. */
  columns?: 2 | 3;
} & ({ 'aria-label': string } | { 'aria-labelledby': string })) {
  return (
    <div
      role="radiogroup"
      {...label}
      className={cn(
        'grid gap-2',
        columns === 3 ? 'sm:grid-cols-3' : 'sm:grid-cols-2',
      )}
    >
      {options.map((option) => {
        const chosen = value === option.value;
        const inEffect = value === undefined && unsetValue === option.value;
        return (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={chosen}
            disabled={option.disabled}
            onClick={() => onChange(option.value)}
            className={cn(
              'flex flex-col gap-1.5 rounded-lg border bg-card p-3 text-left transition-colors hover:bg-muted/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50 disabled:hover:bg-card',
              chosen && 'border-primary bg-primary/5 ring-1 ring-primary',
              inEffect && 'border-dashed border-primary/60',
            )}
          >
            <span className="text-sm font-medium leading-5">
              {option.title}
            </span>
            {option.description && (
              <span className="text-xs leading-relaxed text-muted-foreground">
                {option.description}
              </span>
            )}
            {(option.tag || option.note) && (
              <span className="mt-auto flex flex-wrap items-center gap-x-2 gap-y-1 pt-1">
                {option.tag && (
                  <span className="rounded bg-muted px-1.5 py-0.5 font-mono text-xs text-muted-foreground">
                    {option.tag}
                  </span>
                )}
                {option.note && (
                  <span className="text-xs tabular-nums text-muted-foreground">
                    {option.note}
                  </span>
                )}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
