import { type TranslationKey, useTranslation } from '@broccoli/web-sdk/i18n';

import type { DlqStats } from '@/features/dlq/types';

interface Props {
  stats: DlqStats;
}

/**
 * The label of each message type's card. Typed against the API's counts, so
 * a message type the server adds or drops fails to compile here instead of
 * missing from the summary.
 */
const MESSAGE_TYPE_LABELS = {
  operation_task: 'dlq.stats.operationTask',
  stuck_submission: 'dlq.stats.stuckSubmission',
  stuck_code_run: 'dlq.stats.stuckCodeRun',
  stuck_submission_judgement: 'dlq.stats.stuckSubmissionJudgement',
  hook_event: 'dlq.stats.hookEvent',
} as const satisfies Record<
  keyof DlqStats['unresolved_by_message_type'],
  TranslationKey
>;

type MessageType = keyof typeof MESSAGE_TYPE_LABELS;

export function DlqStatsSummary({ stats }: Props) {
  const { t } = useTranslation();

  const items: {
    labelKey: TranslationKey;
    value: number;
    alert: boolean;
  }[] = [
    {
      labelKey: 'dlq.stats.unresolved',
      value: stats.total_unresolved,
      alert: stats.total_unresolved > 0,
    },
    {
      labelKey: 'dlq.stats.resolved',
      value: stats.total_resolved,
      alert: false,
    },
    ...(Object.keys(MESSAGE_TYPE_LABELS) as MessageType[]).map((type) => ({
      labelKey: MESSAGE_TYPE_LABELS[type],
      value: stats.unresolved_by_message_type[type],
      alert: false,
    })),
  ];

  // One strip of cells. They wrap at a width that holds their labels whole
  // and grow to fill their row, so no row ends in a gap.
  return (
    <dl
      data-testid="dlq-stats-summary"
      className="flex flex-wrap gap-px overflow-hidden rounded-lg bg-border ring-1 ring-border"
    >
      {items.map(({ labelKey, value, alert }) => (
        <div
          key={labelKey}
          className="min-w-0 flex-[1_1_11rem] bg-background px-3 py-2"
        >
          <dt className="whitespace-nowrap text-xs text-muted-foreground">
            {t(labelKey)}
          </dt>
          <dd
            className={`text-lg font-semibold tabular-nums ${
              alert ? 'text-destructive' : 'text-foreground'
            }`}
          >
            {value}
          </dd>
        </div>
      ))}
    </dl>
  );
}
