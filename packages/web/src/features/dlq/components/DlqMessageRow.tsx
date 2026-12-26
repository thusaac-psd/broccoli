import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Badge, Checkbox, Timestamp } from '@broccoli/web-sdk/ui';

import type { DlqMessage } from '@/features/dlq/types';
import { messageTypeMeta } from '@/features/dlq/utils/messageType';

interface Props {
  message: DlqMessage;
  onClick: (id: number) => void;
  selected: boolean;
  onToggle: (id: number) => void;
}

export function DlqMessageRow({ message, onClick, selected, onToggle }: Props) {
  const { t } = useTranslation();
  const meta = messageTypeMeta(message.message_type);
  const Icon = meta.icon;

  return (
    <tr
      onClick={() => onClick(message.id)}
      className="cursor-pointer border-b transition-colors hover:bg-muted/40"
    >
      <td className="w-10 p-3 align-top" onClick={(e) => e.stopPropagation()}>
        <Checkbox
          aria-label={t('dlq.bulk.selectMessage', { id: message.message_id })}
          checked={selected}
          onCheckedChange={() => onToggle(message.id)}
          className="mt-0.5"
        />
      </td>
      <td className="p-3 align-top">
        <div className="flex flex-col gap-1">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onClick(message.id);
            }}
            className="max-w-[16ch] truncate rounded-sm text-left font-mono text-xs hover:underline focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring"
          >
            {message.message_id}
          </button>
          {message.submission_id != null && (
            <span className="text-xs text-muted-foreground">
              {t('dlq.row.submission', { id: message.submission_id })}
            </span>
          )}
        </div>
      </td>
      <td className="p-3 align-top">
        <span className="inline-flex items-center gap-1 rounded-md border bg-muted/30 px-1.5 py-0.5 text-xs">
          <Icon className="h-3 w-3 text-muted-foreground" />
          {meta.labelKey ? t(meta.labelKey) : message.message_type}
        </span>
      </td>
      <td className="p-3 align-top">
        <div className="flex flex-col gap-0.5">
          <span className="font-medium text-xs">{message.error_code}</span>
          <span className="text-xs text-muted-foreground line-clamp-2">
            {message.error_message}
          </span>
        </div>
      </td>
      <td className="p-3 align-top text-center text-sm tabular-nums">
        {message.retry_count}
      </td>
      <td className="p-3 align-top text-xs text-muted-foreground tabular-nums whitespace-nowrap">
        <Timestamp value={message.last_failed_at} format="relative" />
      </td>
      <td className="p-3 align-top">
        {message.resolved ? (
          <Badge variant="secondary">
            {message.resolved_by == null
              ? t('dlq.row.recovered')
              : t('dlq.row.resolved')}
          </Badge>
        ) : (
          <Badge
            variant="outline"
            className="border-destructive/50 text-destructive"
          >
            {t('dlq.row.unresolved')}
          </Badge>
        )}
      </td>
    </tr>
  );
}
