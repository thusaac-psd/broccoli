import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { X } from 'lucide-react';
import type { ReactNode } from 'react';

/**
 * The bar shown above a list while rows are selected: the count, a way to
 * clear the selection, and the actions (`children`). Its props are those of
 * the bulk action bar the web SDK is gaining, so the switch is an import.
 */
export function BulkActionBar({
  selectedCount,
  onClear,
  children,
}: {
  selectedCount: number;
  onClear: () => void;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  if (selectedCount === 0) return null;
  return (
    <div
      role="region"
      aria-label={t('dolos.bulk.region')}
      className="flex flex-wrap items-center gap-2 rounded-lg border border-primary/30 bg-primary/5 px-3 py-2"
    >
      <span className="text-sm font-medium text-foreground">
        {t('dolos.bulk.selected', { count: selectedCount })}
      </span>
      <Button
        variant="ghost"
        size="sm"
        className="h-7 gap-1 text-xs text-muted-foreground"
        onClick={onClear}
      >
        <X className="h-3.5 w-3.5" />
        {t('dolos.bulk.clear')}
      </Button>
      <span className="mx-1 h-5 w-px bg-border" />
      <div className="flex flex-wrap items-center gap-2">{children}</div>
    </div>
  );
}
