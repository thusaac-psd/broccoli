import { type DateInput, useFormat } from '@/i18n';
import { cn } from '@/utils';

/** How a `Timestamp` reads: the `useFormat` formatter it goes through. */
export type TimestampFormat =
  | 'dateTime'
  | 'date'
  | 'longDate'
  | 'time'
  | 'relative';

/**
 * A timestamp as the UI shows it, in the user's language (`useFormat`), as a
 * `<time>` that keeps its words whole: a date such as "2026年5月30日" has no
 * spaces, and a squeezed table column would otherwise break it between any
 * two characters, depending on the machine's fonts. It wraps only at its
 * own spaces ("2026年5月30日 UTC 10:00"). Prose around it keeps the
 * language's normal line breaking. Every timestamp a view renders goes
 * through here; a lint rule refuses a bare `format.dateTime(...)` in JSX.
 */
export function Timestamp({
  value,
  format = 'dateTime',
  className,
}: {
  value: DateInput;
  format?: TimestampFormat;
  className?: string;
}) {
  const formatters = useFormat();
  const date = value instanceof Date ? value : new Date(value);
  return (
    <time
      dateTime={Number.isNaN(date.getTime()) ? undefined : date.toISOString()}
      className={cn('break-keep', className)}
    >
      {formatters[format](value)}
    </time>
  );
}
