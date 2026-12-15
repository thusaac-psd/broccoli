import { useTranslation } from '@/i18n';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/ui/tooltip';
import { cn } from '@/utils';

import type { LiveChannel, LiveReason } from './connection.ts';
import { useLiveStatus } from './use-live.ts';

export interface LiveIndicatorProps {
  /** The channel the page's views listen on. */
  channel: LiveChannel | null;
  /** How often the page reads while not live, to say so; none to omit. */
  pollMs?: number | false;
  className?: string;
}

/**
 * How the page hears of changes, in one short label: "Live", "Connecting"
 * or "Reconnecting" while the stream comes up, otherwise how often it reads
 * ("Reading every 5 s"), with the reason on hover. The one indicator every
 * page that shows its update state uses.
 */
export function LiveIndicator({
  channel,
  pollMs,
  className,
}: LiveIndicatorProps) {
  const { t } = useTranslation();
  const status = useLiveStatus(channel);
  const reason: LiveReason | undefined = status.reason;
  const live = status.state === 'live';
  const coming = reason === 'connecting' || reason === 'reconnecting';
  const label = live
    ? t('live.status.live')
    : reason === 'reconnecting'
      ? t('live.status.reconnecting')
      : reason === 'connecting'
        ? t('live.status.connecting')
        : typeof pollMs === 'number'
          ? t('live.status.polling', { seconds: Math.round(pollMs / 1000) })
          : t('live.status.notLive');
  const detail = live
    ? t('live.reason.live')
    : t(`live.reason.${reason ?? 'connecting'}`);
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          className={cn(
            'inline-flex items-center gap-1.5 text-xs text-muted-foreground',
            className,
          )}
          data-live-state={live ? 'live' : (reason ?? 'polling')}
          role="status"
          aria-label={`${label}: ${detail}`}
        >
          <span
            aria-hidden
            className={cn(
              'size-2 rounded-full',
              live
                ? 'bg-emerald-500'
                : coming
                  ? 'bg-amber-500'
                  : 'bg-muted-foreground/50',
            )}
          />
          {label}
        </span>
      </TooltipTrigger>
      <TooltipContent>{detail}</TooltipContent>
    </Tooltip>
  );
}
