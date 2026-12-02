import { ChevronDown, ChevronUp } from 'lucide-react';
import type { ReactNode } from 'react';

import { useTranslation } from '@/i18n';
import { Button } from '@/ui/button';
import { type ShowMoreState, useShowMore } from '@/ui/use-show-more';

/** The "Show N more" / "Show fewer" button for a `useShowMore` list. */
export function ShowMoreButton({
  state,
  className,
}: {
  state: ShowMoreState<unknown>;
  className?: string;
}) {
  const { t } = useTranslation();
  if (state.hidden > 0) {
    return (
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className={className ?? 'h-7 px-2 text-xs text-muted-foreground'}
        onClick={state.showMore}
      >
        <ChevronDown className="h-3.5 w-3.5" />
        {t('list.showMore', { count: state.next })}
      </Button>
    );
  }
  if (state.expanded) {
    return (
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className={className ?? 'h-7 px-2 text-xs text-muted-foreground'}
        onClick={state.showFewer}
      >
        <ChevronUp className="h-3.5 w-3.5" />
        {t('list.showFewer')}
      </Button>
    );
  }
  return null;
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
