import { useTranslation } from '@broccoli/web-sdk/i18n';

import type { Step } from '../client-issues';
import { useDuration } from '../use-duration';

/** One step in words: what the user did or what the page ran into. */
function useStepText() {
  const { t } = useTranslation();
  return (step: Step): string => {
    const { label } = step;
    const text = (() => {
      switch (step.kind) {
        case 'navigate':
          return t('report.step.navigate', { label });
        case 'click':
          return label
            ? t('report.step.click', { label })
            : t('report.step.clickUnnamed');
        case 'field':
          return label
            ? t('report.step.field', { label })
            : t('report.step.fieldUnnamed');
        case 'editor':
          return t('report.step.editor');
        case 'request_failed':
          return step.status == null
            ? t('report.step.requestNoAnswer', { label })
            : t('report.step.requestFailed', { label, status: step.status });
        case 'crash':
          return t('report.step.crash', { label });
        case 'connection_lost':
          return t('report.step.offline');
        case 'outdated':
          return t('report.step.outdated');
      }
    })();
    return step.times && step.times > 1
      ? t('report.step.times', { text, times: step.times })
      : text;
  };
}

/**
 * The steps that led up to a report, oldest first, each with how long
 * before the report it happened: shown to the user before they send it and
 * to staff reading it.
 */
export function StepList({
  steps,
  className = '',
}: {
  steps: readonly Step[];
  className?: string;
}) {
  const { t } = useTranslation();
  const duration = useDuration();
  const text = useStepText();
  return (
    <ol className={`space-y-0.5 ${className}`}>
      {steps.map((step, i) => (
        // A step can repeat; its place in the list is its identity.
        // eslint-disable-next-line react-x/no-array-index-key
        <li key={i} className="flex gap-2">
          <span className="w-20 shrink-0 tabular-nums text-muted-foreground">
            {t('report.step.ago', { duration: duration(step.secs_ago) })}
          </span>
          <span className="min-w-0 break-words">{text(step)}</span>
        </li>
      ))}
    </ol>
  );
}
