import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, WithTooltip } from '@broccoli/web-sdk/ui';
import { GitCompareArrows, X } from 'lucide-react';
import { useNavigate } from 'react-router';

import {
  comparePath,
  orderPair,
} from '@/features/submission/compare/compare-model';
import type { CompareSelection } from '@/features/submission/hooks/use-compare-selection';

/** Turns row picking for a comparison on and off; staff only. */
export function CompareSelectionToggle({
  compare,
  onEnter,
}: {
  compare: CompareSelection;
  /** Runs as the mode turns on, to leave any other selection mode. */
  onEnter?: () => void;
}) {
  const { t } = useTranslation();
  if (!compare.allowed) return null;
  return (
    <Button
      className="h-9 shrink-0"
      variant={compare.active ? 'secondary' : 'outline'}
      onClick={() => {
        if (!compare.active) onEnter?.();
        compare.toggle();
      }}
    >
      <GitCompareArrows className="mr-1 h-4 w-4" />
      {compare.active
        ? t('submissionCompare.list.exitMode')
        : t('submissionCompare.list.enterMode')}
    </Button>
  );
}

/** The two picks and the button that opens them side by side. */
export function CompareSelectionBar({
  compare,
  contestId,
}: {
  compare: CompareSelection;
  contestId?: number;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  if (!compare.active) return null;
  const [first, second] = compare.picked;
  return (
    <div className="flex flex-wrap items-center gap-2 rounded-md border border-dashed px-3 py-2">
      <span className="text-sm text-muted-foreground">
        {compare.picked.length === 2
          ? t('submissionCompare.list.ready')
          : t('submissionCompare.list.hint', {
              count: 2 - compare.picked.length,
            })}
      </span>
      {compare.picked.map((id) => (
        <span
          key={id}
          className="inline-flex items-center gap-1 rounded-md border bg-muted/50 py-0.5 pl-2 pr-0.5 font-mono text-xs tabular-nums"
        >
          #{id}
          <WithTooltip content={t('submissionCompare.list.unpick', { id })}>
            <button
              type="button"
              onClick={() => compare.remove(id)}
              aria-label={t('submissionCompare.list.unpick', { id })}
              className="rounded-sm p-0.5 text-muted-foreground hover:bg-muted hover:text-foreground"
            >
              <X className="h-3 w-3" />
            </button>
          </WithTooltip>
        </span>
      ))}
      <Button
        className="ml-auto h-8"
        disabled={second === undefined}
        onClick={() => {
          if (first === undefined || second === undefined) return;
          const [a, b] = orderPair(first, second);
          void navigate(comparePath(a, b, contestId));
        }}
      >
        <GitCompareArrows className="mr-1 h-4 w-4" />
        {t('submissionCompare.list.open')}
      </Button>
    </div>
  );
}
