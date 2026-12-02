import { cn } from '@broccoli/web-sdk/utils';

/**
 * A row of pill tabs, each with how many threads it holds, for switching
 * between the views of a Q&A list. `urgent` marks the counts that wait on
 * the reader, in amber.
 */
export function ViewTabs<V extends string>({
  views,
  value,
  labelOf,
  counts,
  urgent,
  label,
  onChange,
}: {
  views: readonly V[];
  value: V;
  labelOf: (view: V) => string;
  counts: Record<V, number>;
  urgent?: (view: V) => boolean;
  label: string;
  onChange: (view: V) => void;
}) {
  return (
    <div
      role="tablist"
      aria-label={label}
      className="-mx-1 flex gap-1 overflow-x-auto px-1 pb-1"
    >
      {views.map((v) => {
        const active = v === value;
        return (
          <button
            key={v}
            type="button"
            role="tab"
            aria-selected={active}
            onClick={() => onChange(v)}
            className={cn(
              'flex shrink-0 items-center gap-1.5 rounded-full border px-3 py-1 text-sm transition-colors',
              active
                ? 'border-primary bg-primary text-primary-foreground'
                : 'bg-background hover:bg-muted',
            )}
          >
            {labelOf(v)}
            <span
              className={cn(
                'rounded-full px-1.5 text-xs tabular-nums',
                active
                  ? 'bg-primary-foreground/20'
                  : urgent?.(v) && counts[v] > 0
                    ? 'bg-amber-500 text-white'
                    : 'bg-muted text-muted-foreground',
              )}
            >
              {counts[v]}
            </span>
          </button>
        );
      })}
    </div>
  );
}
