import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  BulkActionBar,
  Button,
  Checkbox,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { GitCompareArrows, Loader2, RotateCcw } from 'lucide-react';
import { useNavigate } from 'react-router';

import {
  comparePath,
  orderPair,
} from '@/features/submission/compare/compare-model';
import type { SubmissionSelection } from '@/features/submission/hooks/use-submission-selection';

/**
 * What a submission list's selection can do: open two side by side, and
 * queue a rejudge for a viewer who may rejudge. Shown while anything is
 * selected.
 */
export function SubmissionSelectionBar({
  selection,
  contestId,
}: {
  selection: SubmissionSelection;
  contestId?: number;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [confirm, confirmDialog] = useConfirmDialog();
  const count = selection.selected.size;
  return (
    <>
      <BulkActionBar
        selectedCount={count}
        matchingCount={selection.matchingCount}
        onSelectAllMatching={
          selection.selectingMatching ? undefined : selection.selectMatching
        }
        onClear={selection.clear}
      >
        {selection.selectingMatching && (
          <span role="status" className="flex items-center gap-1 text-xs">
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
            {t('submissions.selectingMatching', {
              count: selection.matchingCount ?? 0,
            })}
          </span>
        )}
        <Button
          variant="outline"
          className="h-8"
          disabled={count !== 2}
          onClick={() => {
            const [a, b] = orderPair(
              ...([...selection.selected] as [number, number]),
            );
            void navigate(comparePath(a, b, contestId));
          }}
        >
          <GitCompareArrows className="mr-1 h-4 w-4" />
          {t('submissionCompare.list.open')}
        </Button>
        {selection.canRejudge && (
          <>
            <label className="inline-flex items-center gap-2 text-xs text-muted-foreground">
              <Checkbox
                checked={selection.applyImmediately}
                onCheckedChange={(checked) =>
                  selection.setApplyImmediately(checked === true)
                }
              />
              {t('submissions.bulkRejudge.applyImmediately')}
            </label>
            <Button
              className="h-8"
              disabled={selection.pending || selection.selectingMatching}
              onClick={() =>
                confirm({
                  title: t('submissions.bulkRejudge.confirmTitle', { count }),
                  description: selection.applyImmediately
                    ? t('submissions.bulkRejudge.confirmImmediately')
                    : t('submissions.bulkRejudge.confirmLater'),
                  confirmLabel: t('submissions.bulkRejudge.confirmAction', {
                    count,
                  }),
                  onConfirm: selection.submit,
                  failureMessage: selection.failureMessage,
                })
              }
            >
              {selection.pending ? (
                <Loader2 className="mr-1 h-4 w-4 animate-spin" />
              ) : (
                <RotateCcw className="mr-1 h-4 w-4" />
              )}
              {t('submissions.bulkRejudge.action')}
            </Button>
          </>
        )}
      </BulkActionBar>
      {confirmDialog}
    </>
  );
}
