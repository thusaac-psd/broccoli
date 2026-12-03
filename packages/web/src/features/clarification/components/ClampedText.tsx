import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { useLayoutEffect, useRef, useState } from 'react';

const CLAMP = {
  2: 'line-clamp-2',
  3: 'line-clamp-3',
  4: 'line-clamp-4',
  6: 'line-clamp-6',
} as const;

/**
 * Text cut to a few lines, with "Show all" when there is more, so one long
 * message cannot push a whole list off the screen.
 */
export function ClampedText({
  text,
  lines = 3,
  className,
}: {
  text: string;
  lines?: keyof typeof CLAMP;
  className?: string;
}) {
  const { t } = useTranslation();
  const ref = useRef<HTMLParagraphElement>(null);
  const [open, setOpen] = useState(false);
  const [overflows, setOverflows] = useState(false);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || open) return;
    const measure = () => setOverflows(el.scrollHeight > el.clientHeight + 1);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [text, open]);

  return (
    <div className={className}>
      <p
        ref={ref}
        className={cn('whitespace-pre-wrap break-words', !open && CLAMP[lines])}
      >
        {text}
      </p>
      {(overflows || open) && (
        <button
          type="button"
          className="text-xs font-medium text-primary underline-offset-2 hover:underline"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open
            ? t('clarification.list.showLess')
            : t('clarification.list.showAll')}
        </button>
      )}
    </div>
  );
}
