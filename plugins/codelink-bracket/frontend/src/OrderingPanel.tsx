import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, WithTooltip } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ExternalLink, Lock } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import type { ProblemInfo } from './hooks/useContestData';
import { problemPath } from './lib/links';
import { canSubmitOrder, isSubmittedOrder } from './lib/ordering';
import { SortableList } from './SortableList';
import type { MaskedGroup } from './types';

interface OrderingPanelProps {
  contestId: number;
  /** The OPPONENT's problem group, as this viewer sees it (masked). */
  opponentGroup: MaskedGroup;
  /** This viewer's earlier ranking, if they already sent one. */
  submittedOrder: MaskedGroup | null;
  problems: ReadonlyMap<number, ProblemInfo>;
  onSubmit: (order: number[]) => void;
  submitting: boolean;
  disabled?: boolean;
}

/**
 * The player ranks the opponent's problems by dragging them into the
 * order the opponent must solve them. The list always holds exactly the
 * visible group, so any arrangement is a valid permutation; `canSubmitOrder`
 * is still checked, and also covers the one case dragging cannot: part of the
 * group not being visible yet.
 */
export function OrderingPanel({
  contestId,
  opponentGroup,
  submittedOrder,
  problems,
  onSubmit,
  submitting,
  disabled = false,
}: OrderingPanelProps) {
  const { t } = useTranslation();
  const visible = opponentGroup.filter((id): id is number => id !== null);
  const initial =
    submittedOrder && submittedOrder.every((id) => id !== null)
      ? (submittedOrder as number[])
      : visible;
  const [order, setOrder] = useState<number[]>(initial);

  if (visible.length < opponentGroup.length) {
    return (
      <p className="rounded-lg border border-dashed border-border p-4 text-sm text-muted-foreground">
        {t('codelink-bracket.ordering.hidden')}
      </p>
    );
  }

  const alreadySubmitted = submittedOrder !== null;
  const saved = isSubmittedOrder(order, submittedOrder);
  const canSubmit =
    canSubmitOrder(order, opponentGroup) && !saved && !submitting && !disabled;

  return (
    <div className="space-y-3">
      <div className="text-sm text-muted-foreground">
        <p>{t('codelink-bracket.ordering.instructions')}</p>
        <p>{t('codelink-bracket.ordering.hint')}</p>
      </div>
      <SortableList
        items={order}
        getKey={(id) => id}
        onChange={setOrder}
        disabled={submitting || disabled}
        renderItem={(id) => {
          const p = problems.get(id);
          return (
            <div className="flex items-center justify-between gap-2">
              <span className="truncate">
                <span className="font-mono font-semibold">
                  {p?.label ?? `#${id}`}
                </span>
                {p && (
                  <span className="ml-2 text-muted-foreground">{p.title}</span>
                )}
              </span>
              <WithTooltip content={t('codelink-bracket.ordering.openProblem')}>
                <Link
                  to={problemPath(contestId, id)}
                  target="_blank"
                  onClick={(e) => e.stopPropagation()}
                  className="shrink-0 text-muted-foreground hover:text-foreground"
                  aria-label={t('codelink-bracket.ordering.openProblem')}
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                </Link>
              </WithTooltip>
            </div>
          );
        }}
      />
      <div className="flex items-center justify-between gap-3">
        <p
          role="status"
          className={cn(
            'text-xs',
            saved
              ? 'text-muted-foreground'
              : 'text-amber-700 dark:text-amber-300',
          )}
        >
          {t(
            `codelink-bracket.ordering.${
              saved ? 'resubmit' : alreadySubmitted ? 'changed' : 'unsent'
            }`,
          )}
        </p>
        <Button
          type="button"
          disabled={!canSubmit}
          onClick={() => onSubmit(order)}
        >
          <Lock className="mr-1.5 h-3.5 w-3.5" />
          {submitting
            ? t('codelink-bracket.ordering.submitting')
            : alreadySubmitted
              ? t('codelink-bracket.ordering.update')
              : t('codelink-bracket.ordering.submit')}
        </Button>
      </div>
    </div>
  );
}
