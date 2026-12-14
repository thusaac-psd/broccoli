import { useTranslation } from '@broccoli/web-sdk/i18n';
import { getVerdictLabel } from '@broccoli/web-sdk/submission';
import { useCallback } from 'react';

/**
 * A report outcome's name in the viewer's language: a verdict as every
 * submission list names it, an ended submission by how it ended, and the
 * submissions still being judged.
 */
export function useOutcomeLabel(): (outcome: string) => string {
  const { t } = useTranslation();
  return useCallback(
    (outcome: string) => {
      switch (outcome) {
        case 'CompilationError':
          return t('result.compilationError');
        case 'Pending':
          return t('contestReport.pending');
        default:
          return getVerdictLabel(outcome, t);
      }
    },
    [t],
  );
}
