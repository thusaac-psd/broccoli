import { unsettledMessageKey } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useConfirmDialog } from '@broccoli/web-sdk/ui';
import type { ReactNode } from 'react';

import { useIcpcApi } from './useIcpcApi';

/**
 * Reveals a contest's final board to everyone, after a confirmation: the
 * one way the scoreboard and the results presentation unfreeze a board.
 * Revealing cannot be undone from the UI. A failure stays in the dialog, so
 * the organizer never believes it succeeded. `onSettled` runs after the
 * request, whatever its outcome, so the caller can refetch what it shows.
 */
export function useRevealFinalBoard(
  contestId: number | undefined,
  onSettled: () => Promise<unknown>,
): [() => void, ReactNode] {
  const api = useIcpcApi();
  const { t } = useTranslation();
  const [confirm, dialog] = useConfirmDialog();
  const reveal = () => {
    if (!contestId) return;
    confirm({
      title: t('icpc.scoreboard.revealConfirm'),
      confirmLabel: t('icpc.scoreboard.reveal'),
      destructive: true,
      failureMessage: t('icpc.scoreboard.revealFailed'),
      onConfirm: async () => {
        const result = await api.reveal(contestId);
        await onSettled();
        // It may or may not be revealed: the refetched view shows which.
        if (!result.settled) {
          throw new Error(t(unsettledMessageKey(result.outcome)));
        }
      },
    });
  };
  return [reveal, dialog];
}
