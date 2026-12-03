import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { CheckCheck, Loader2, RotateCcw } from 'lucide-react';

/**
 * What is picked for a bulk action and the actions on it. Picking the whole
 * page offers every match of the filter, when the filter narrows the list.
 */
export function DlqBulkBar({
  pickedCount,
  allMatching,
  matchingCount,
  pageFullyPicked,
  canPickAllMatching,
  pending,
  onPickAllMatching,
  onClear,
  onRetry,
  onResolve,
}: {
  pickedCount: number;
  allMatching: boolean;
  matchingCount: number;
  pageFullyPicked: boolean;
  canPickAllMatching: boolean;
  pending: boolean;
  onPickAllMatching: () => void;
  onClear: () => void;
  onRetry: () => void;
  onResolve: () => void;
}) {
  const { t } = useTranslation();
  if (pickedCount === 0 && !allMatching) return null;
  return (
    <div className="mb-3 flex flex-wrap items-center gap-2 rounded-md border border-dashed px-3 py-2 text-sm">
      <span className="tabular-nums">
        {allMatching
          ? t('dlq.bulk.allMatchingPicked', { count: matchingCount })
          : t('dlq.bulk.picked', { count: pickedCount })}
      </span>
      {!allMatching &&
        pageFullyPicked &&
        canPickAllMatching &&
        matchingCount > pickedCount && (
          <Button
            variant="link"
            className="h-8 px-1"
            onClick={onPickAllMatching}
          >
            {t('dlq.bulk.pickAllMatching', { count: matchingCount })}
          </Button>
        )}
      <Button variant="ghost" className="h-8" onClick={onClear}>
        {t('dlq.bulk.clear')}
      </Button>
      <div className="ml-auto flex gap-2">
        <Button
          variant="outline"
          className="h-8"
          disabled={pending}
          onClick={onResolve}
        >
          <CheckCheck className="mr-1 h-4 w-4" />
          {t('dlq.bulk.resolve')}
        </Button>
        <Button className="h-8" disabled={pending} onClick={onRetry}>
          {pending ? (
            <Loader2 className="mr-1 h-4 w-4 animate-spin" />
          ) : (
            <RotateCcw className="mr-1 h-4 w-4" />
          )}
          {t('dlq.bulk.retry')}
        </Button>
      </div>
    </div>
  );
}
