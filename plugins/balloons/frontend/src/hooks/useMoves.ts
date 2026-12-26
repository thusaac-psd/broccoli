import { useErrorMessage } from '@broccoli/web-sdk/api';
import { unsettledMessageKey } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { toast } from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useMemo, useState } from 'react';

import { balloonKeys, useBalloonsApi } from '../lib/api';
import { dropItems, missedOutcomes } from '../lib/board';
import type { Item, Line, Move, Outcome, Page, TeamCard } from '../types';

interface MoveOptions {
  /** Deliver balloons another runner holds. */
  force?: boolean;
  /** Called with the outcomes once the server answered. */
  onDone?: (outcomes: Outcome[]) => void;
}

/**
 * Moves on the board: each shows at once, then takes the server's word for
 * where every balloon stands, and says which balloons another runner got to
 * first. A move that fails or whose outcome is unknown puts the board back
 * as the server has it.
 */
export function useMoves(contestId: number, me: number) {
  const { t } = useTranslation();
  const format = useFormat();
  const errorMessage = useErrorMessage();
  const api = useBalloonsApi(contestId);
  const queryClient = useQueryClient();
  const lists = useMemo(() => balloonKeys.lists(contestId), [contestId]);
  const [pending, setPending] = useState(0);

  const refresh = useCallback(() => {
    void queryClient.invalidateQueries({
      queryKey: balloonKeys.all(contestId),
    });
  }, [contestId, queryClient]);

  const move = useCallback(
    async (kind: Move, items: Item[], options: MoveOptions = {}) => {
      if (items.length === 0) return;
      // A poll answering mid-move would show the list from before it.
      await queryClient.cancelQueries({ queryKey: lists });
      queryClient.setQueriesData<Page<TeamCard | Line>>(
        { queryKey: lists },
        (page) => (page ? dropItems(page, items) : page),
      );
      setPending((n) => n + 1);
      try {
        const result = await api.move(kind, items, options.force ?? false);
        if (!result.settled) {
          toast.error(t(unsettledMessageKey(result.outcome)));
          return;
        }
        const outcomes = result.data?.items ?? [];
        const missed = missedOutcomes(kind, outcomes, me, options.force);
        if (missed.length > 0) {
          const names = [
            ...new Set(
              missed
                .filter((o) => o.runner_id !== me)
                .map((o) => o.runner_name)
                .filter((n): n is string => !!n),
            ),
          ];
          toast.warning(
            names.length > 0
              ? t('balloons.toast.someoneElse', {
                  count: missed.length,
                  runner: format.list(names),
                })
              : t('balloons.toast.moved', { count: missed.length }),
          );
        }
        options.onDone?.(outcomes);
      } catch (error) {
        toast.error(errorMessage(error, t('balloons.toast.failed')));
      } finally {
        setPending((n) => n - 1);
        refresh();
      }
    },
    [api, errorMessage, format, lists, me, queryClient, refresh, t],
  );

  return { move, busy: pending > 0 };
}
