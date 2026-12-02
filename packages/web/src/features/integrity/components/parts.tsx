import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Tooltip, TooltipContent, TooltipTrigger } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Globe, Laptop, Terminal } from 'lucide-react';
import { useMemo } from 'react';
import { Link } from 'react-router';

import { deviceTone } from '../display';
import type { ShowMoreState } from '../show-more';
import { type Device, summarizeClient } from '../timeline-model';

export type ActivityUser = {
  id: number;
  username: string;
  display_name: string;
  is_deleted: boolean;
  is_participant: boolean;
};

/** The dot that marks which device an entry came from. */
export function DeviceDot({
  device,
  className,
}: {
  device: Device | undefined;
  className?: string;
}) {
  return (
    <span
      aria-hidden
      className={cn(
        'inline-block size-2.5 shrink-0 rounded-full',
        device ? deviceTone(device.number) : 'bg-muted-foreground/40',
        className,
      )}
    />
  );
}

/**
 * An address, in a monospace chip. Pressing it narrows the timeline to it;
 * one both people of a comparison used is marked.
 */
export function AddressChip({
  address,
  shared,
  active,
  onSelect,
}: {
  address: string;
  shared?: boolean;
  active?: boolean;
  onSelect?: (address: string) => void;
}) {
  const { t } = useTranslation();
  const chip = (
    <span
      className={cn(
        'inline-flex items-center gap-1 rounded border px-1.5 py-0.5 font-mono text-[11px] leading-none tabular-nums',
        shared
          ? 'border-amber-500/60 bg-amber-500/15 text-amber-900 dark:text-amber-200'
          : 'bg-muted/60 text-foreground',
        active && 'ring-2 ring-primary',
        onSelect && 'cursor-pointer hover:border-primary',
      )}
    >
      <Globe className="size-3 opacity-60" aria-hidden />
      {address}
    </span>
  );
  const body = onSelect ? (
    <button
      type="button"
      onClick={() => onSelect(address)}
      aria-pressed={active}
      aria-label={t('integrity.address.filter', { address })}
      className="rounded focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring"
    >
      {chip}
    </button>
  ) : (
    chip
  );
  if (!shared) return body;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span className="inline-flex">{body}</span>
      </TooltipTrigger>
      <TooltipContent>{t('integrity.address.bothUsed')}</TooltipContent>
    </Tooltip>
  );
}

/** A person's display name and username, linked to their timeline. */
export function PersonLink({
  contestId,
  person,
  withUserId,
  className,
}: {
  contestId: number;
  person: ActivityUser | undefined;
  withUserId?: number;
  className?: string;
}) {
  const { t } = useTranslation();
  if (!person) {
    return (
      <span className={cn('text-muted-foreground', className)}>
        {t('integrity.person.unknown')}
      </span>
    );
  }
  const to =
    `/contests/${contestId}/integrity/${person.id}` +
    (withUserId ? `?with=${withUserId}` : '');
  return (
    <Link
      to={to}
      className={cn(
        'font-medium text-foreground hover:text-primary hover:underline',
        className,
      )}
    >
      {person.display_name || person.username}
    </Link>
  );
}

/** The icon of a client: a terminal for the CLI, a laptop for a browser. */
export function ClientIcon({
  userAgent,
  className,
}: {
  userAgent: string | null | undefined;
  className?: string;
}) {
  const kind = summarizeClient(userAgent).kind;
  const Icon = kind === 'cli' ? Terminal : Laptop;
  return <Icon className={cn('size-3.5', className)} aria-hidden />;
}

/** The time of day to the second, in the viewer's language and zone. */
export function ClockTime({
  at,
  className,
}: {
  at: number;
  className?: string;
}) {
  const { locale } = useTranslation();
  const format = useMemo(
    () =>
      new Intl.DateTimeFormat(locale, {
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
        hourCycle: 'h23',
      }),
    [locale],
  );
  const date = new Date(at);
  return (
    <time
      dateTime={date.toISOString()}
      title={date.toISOString()}
      className={cn('font-mono tabular-nums', className)}
    >
      {format.format(date)}
    </time>
  );
}

/**
 * The controls under a list shown a page at a time: the next page, the whole
 * list when more than a page is left, and back to the first page.
 */
export function ShowMore({
  state,
  className,
}: {
  state: ShowMoreState;
  className?: string;
}) {
  const { t } = useTranslation();
  if (state.hidden === 0 && !state.expanded) return null;
  return (
    <div
      className={cn(
        'flex flex-wrap items-center gap-x-3 gap-y-1 text-xs font-medium',
        className,
      )}
    >
      {state.hidden > 0 && (
        <button
          type="button"
          className="text-primary hover:underline"
          onClick={state.more}
        >
          {t('integrity.more.next', { count: state.next })}
        </button>
      )}
      {state.hidden > state.next && (
        <button
          type="button"
          className="text-muted-foreground hover:text-foreground hover:underline"
          onClick={state.all}
        >
          {t('integrity.more.all', { count: state.hidden })}
        </button>
      )}
      {state.expanded && (
        <button
          type="button"
          className="text-muted-foreground hover:text-foreground hover:underline"
          onClick={state.fewer}
        >
          {t('integrity.more.fewer')}
        </button>
      )}
    </div>
  );
}
