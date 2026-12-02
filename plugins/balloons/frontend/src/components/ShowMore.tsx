import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { ChevronDown } from 'lucide-react';
import { type ReactNode, useState } from 'react';

/**
 * The first `step` of `items`, growing by `step` each time the reader asks
 * for more, so a list of hundreds renders a screenful at a time.
 */
export function useShowMore<T>(items: T[], step: number) {
  const [limit, setLimit] = useState(step);
  return {
    visible: items.slice(0, limit),
    hidden: Math.max(0, items.length - limit),
    more: () => setLimit((l) => l + step),
  };
}

/** "Show 12 more", or nothing once the whole list shows. */
export function ShowMoreButton({
  hidden,
  step,
  onClick,
}: {
  hidden: number;
  step: number;
  onClick: () => void;
}) {
  const { t } = useTranslation();
  if (hidden === 0) return null;
  return (
    <Button variant="outline" className="h-10 w-full" onClick={onClick}>
      <ChevronDown className="mr-1.5 h-4 w-4" aria-hidden />
      {t('balloons.showMore', {
        count: Math.min(hidden, step),
        total: String(hidden),
      })}
    </Button>
  );
}

/**
 * `items` a step at a time, for a list rendered inside a loop where a hook
 * cannot be called: `children` renders the visible part.
 */
export function Capped<T>({
  items,
  step,
  children,
}: {
  items: T[];
  step: number;
  children: (visible: T[]) => ReactNode;
}) {
  const { visible, hidden, more } = useShowMore(items, step);
  return (
    <>
      {children(visible)}
      {hidden > 0 && (
        <div className="p-2">
          <ShowMoreButton hidden={hidden} step={step} onClick={more} />
        </div>
      )}
    </>
  );
}
