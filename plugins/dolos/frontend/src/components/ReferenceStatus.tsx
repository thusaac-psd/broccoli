import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';

import { comparingReferences, runError } from '../lib/format';
import type { ProblemStatus } from '../types';

/** The published matches stay visible until a complete comparison replaces them. */
export function ReferenceStatus({ problems }: { problems: ProblemStatus[] }) {
  const { t } = useTranslation();
  const format = useFormat();
  const pending = problems.filter(comparingReferences);
  const failed = problems.filter((p) => p.reference_status === 'failed');
  const unchecked = problems.filter(
    (p) => p.reference_count > 0 && !p.has_results && !p.pending,
  );
  if (!pending.length && !failed.length && !unchecked.length) return null;
  const labels = (rows: ProblemStatus[]) =>
    format.list(rows.map((p) => p.label));
  return (
    <div className="w-full space-y-1 text-xs wrap-anywhere">
      {pending.length > 0 && (
        <p role="status" className="text-muted-foreground">
          {t('dolos.matches.comparing', { problems: labels(pending) })}
        </p>
      )}
      {failed.map((p) => (
        <p key={p.problem_id} role="alert" className="text-destructive">
          {t('dolos.matches.failed', { problem: p.label })}{' '}
          {runError(t, p.reference_error)}
        </p>
      ))}
      {[...pending, ...failed].some((p) => p.reference_pass_id != null) && (
        <p className="text-muted-foreground">
          {t('dolos.matches.previousResults')}
        </p>
      )}
      {unchecked.length > 0 && (
        <p className="text-muted-foreground">
          {t('dolos.matches.unchecked', { problems: labels(unchecked) })}
        </p>
      )}
    </div>
  );
}
