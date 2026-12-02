import { ChevronDown, ChevronUp } from 'lucide-react';
import type { ReactNode } from 'react';

import { useTranslation } from '@/i18n';
import { Button } from '@/ui/button';
import { type ShowMoreState, useShowMore } from '@/ui/use-show-more';
import { cn } from '@/utils/cn';

const BUTTON = 'h-9 px-2 text-xs text-muted-foreground sm:h-7';

/**
 * The "Show N more" and "Show fewer" buttons for a `useShowMore` list. A list
 * revealed a step at a time offers both once it has grown.
 */
export function ShowMoreButton({
  state,
  className,
}: {
  state: ShowMoreState<unknown>;
  className?: string;
}) {
  const { t } = useTranslation();
  if (state.hidden === 0 && !state.expanded) return null;
  return (
    <div className="flex flex-wrap items-center gap-1">
      {state.hidden > 0 && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-expanded={false}
          className={cn(BUTTON, className)}
          onClick={state.showMore}
        >
          <ChevronDown className="h-3.5 w-3.5" />
          {t('list.showMore', { count: state.next })}
        </Button>
      )}
      {state.expanded && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-expanded
          className={cn(BUTTON, className)}
          onClick={state.showFewer}
        >
          <ChevronUp className="h-3.5 w-3.5" />
          {t('list.showFewer')}
        </Button>
      )}
    </div>
  );
}

/**
 * Render the first `limit` items of a list that can grow long, with a button
 * that reveals the rest (`step` at a time, if given) and collapses it again.
 */
export function ShowMoreList<T>({
  items,
  limit = 5,
  step,
  resetKey,
  children,
  buttonClassName,
}: {
  items: readonly T[];
  limit?: number;
  step?: number;
  resetKey?: unknown;
  children: (shown: readonly T[]) => ReactNode;
  buttonClassName?: string;
}) {
  const state = useShowMore(items, limit, { step, resetKey });
  return (
    <>
      {children(state.shown)}
      <ShowMoreButton state={state} className={buttonClassName} />
    </>
  );
}
