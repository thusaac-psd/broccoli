import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Checkbox, useConfirmDialog } from '@broccoli/web-sdk/ui';
import { GitCompareArrows, Loader2, RotateCcw } from 'lucide-react';
import { useNavigate } from 'react-router';

import {
  comparePath,
  orderPair,
} from '@/features/submission/compare/compare-model';
import type { BulkRejudge } from '@/features/submission/hooks/use-bulk-rejudge';

/** Turns bulk mode on and off; nothing for a viewer who may not rejudge. */
export function BulkRejudgeToggle({
  bulk,
  onEnter,
}: {
  bulk: BulkRejudge;
  /** Runs as the mode turns on, to leave any other selection mode. */
  onEnter?: () => void;
}) {
  const { t } = useTranslation();
  if (!bulk.allowed) return null;
  return (
    <Button
      className="h-9 shrink-0"
      variant={bulk.active ? 'secondary' : 'outline'}
      onClick={() => {
        if (!bulk.active) onEnter?.();
        bulk.toggle();
      }}
    >
      <RotateCcw className="mr-1 h-4 w-4" />
      {bulk.active
        ? t('submissions.bulkRejudge.exitMode')
        : t('submissions.bulkRejudge.enterMode')}
    </Button>
  );
}

/**
 * The selection tools and the rejudge action, while bulk mode is on. Two
 * selected rows can also be opened side by side.
 */
export function BulkRejudgeBar({
  bulk,
  contestId,
}: {
  bulk: BulkRejudge;
  contestId?: number;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [confirm, confirmDialog] = useConfirmDialog();
  if (!bulk.active) return null;
  const count = bulk.selected.size;
  const noMatches = bulk.matchingLoading || bulk.matchingIds.length === 0;
  return (
    <div className="flex flex-wrap items-center gap-2 rounded-md border border-dashed px-3 py-2">
      <Button
        variant="outline"
        className="h-8"
        disabled={noMatches}
        onClick={bulk.selectMatching}
      >
        {t('submissions.selection.selectMatched')}
      </Button>
      <Button
        variant="outline"
        className="h-8"
        disabled={noMatches}
        onClick={bulk.unselectMatching}
      >
        {t('submissions.selection.unselectMatched')}
      </Button>
      <Button
        variant="ghost"
        className="h-8"
        disabled={bulk.selected.size === 0}
        onClick={bulk.clear}
      >
        {t('submissions.selection.clear')}
      </Button>
      {count === 2 && (
        <Button
          variant="outline"
          className="h-8"
          onClick={() => {
            const [a, b] = orderPair(
              ...([...bulk.selected] as [number, number]),
            );
            void navigate(comparePath(a, b, contestId));
          }}
        >
          <GitCompareArrows className="mr-1 h-4 w-4" />
          {t('submissionCompare.list.open')}
        </Button>
      )}
      <span className="text-xs text-muted-foreground tabular-nums">
        {t('submissions.selection.selectedCount', {
          count: bulk.selected.size,
        })}{' '}
        ·{' '}
        {t('submissions.selection.matchingCount', {
          count: bulk.matchingIds.length,
        })}
      </span>
      <label className="inline-flex items-center gap-2 text-xs text-muted-foreground">
        <Checkbox
          checked={bulk.applyImmediately}
          onCheckedChange={(checked) =>
            bulk.setApplyImmediately(checked === true)
          }
        />
        {t('submissions.bulkRejudge.applyImmediately')}
      </label>
      <Button
        className="h-8 ml-auto"
        disabled={bulk.pending || count === 0}
        onClick={() =>
          confirm({
            title: t('submissions.bulkRejudge.confirmTitle', { count }),
            description: bulk.applyImmediately
              ? t('submissions.bulkRejudge.confirmImmediately')
              : t('submissions.bulkRejudge.confirmLater'),
            confirmLabel: t('submissions.bulkRejudge.confirmAction', {
              count,
            }),
            onConfirm: bulk.submit,
            failureMessage: bulk.failureMessage,
          })
        }
      >
        {bulk.pending ? (
          <Loader2 className="mr-1 h-4 w-4 animate-spin" />
        ) : (
          <RotateCcw className="mr-1 h-4 w-4" />
        )}
        {t('submissions.bulkRejudge.action')}
      </Button>
      {confirmDialog}
    </div>
  );
}
