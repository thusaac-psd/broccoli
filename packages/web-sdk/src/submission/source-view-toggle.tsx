import { Loader2 } from 'lucide-react';

import { useTranslation } from '@/i18n';
import type { SourceView } from '@/submission/source-view';
import { commonSourceViews } from '@/submission/use-source-view';
import { cn } from '@/utils';

/**
 * Picks how sources show: as submitted, formatted, or with macros expanded.
 * Shows nothing when the languages offer only the source as submitted.
 */
export function SourceViewToggle({
  languages,
  value,
  onChange,
  busy = false,
  className,
}: {
  languages: string[];
  value: SourceView;
  onChange: (view: SourceView) => void;
  /** A view is being computed. */
  busy?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  const views = commonSourceViews(languages);
  if (views.length < 2) return null;
  const current = views.includes(value) ? value : 'original';
  const label: Record<SourceView, string> = {
    original: t('sourceView.original'),
    formatted: t('sourceView.formatted'),
    expanded: t('sourceView.expanded'),
  };
  const hint: Record<SourceView, string> = {
    original: t('sourceView.originalHint'),
    formatted: t('sourceView.formattedHint'),
    expanded: t('sourceView.expandedHint'),
  };
  return (
    <div
      role="group"
      aria-label={t('sourceView.label')}
      aria-busy={busy}
      className={cn(
        'inline-flex items-center gap-0.5 rounded-md border bg-muted/40 p-0.5',
        className,
      )}
    >
      {views.map((view) => (
        <button
          key={view}
          type="button"
          aria-pressed={current === view}
          title={hint[view]}
          onClick={() => onChange(view)}
          className={cn(
            'inline-flex h-7 items-center gap-1 whitespace-nowrap rounded px-2 text-xs text-muted-foreground hover:text-foreground',
            current === view && 'bg-background text-foreground shadow-sm',
          )}
        >
          {busy && current === view && (
            <Loader2 className="h-3 w-3 animate-spin" aria-hidden />
          )}
          {label[view]}
        </button>
      ))}
    </div>
  );
}
