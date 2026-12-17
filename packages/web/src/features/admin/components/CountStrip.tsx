import { cn } from '@broccoli/web-sdk/utils';

/** One strip of compact counters, two to a line on a phone. */
export function CountStrip({
  cells,
}: {
  cells: readonly { label: string; value: number | string; warn?: boolean }[];
}) {
  return (
    <div
      className="grid grid-cols-2 divide-x divide-y rounded-md border sm:grid-cols-[repeat(var(--cells),minmax(0,1fr))] sm:divide-y-0"
      style={{ '--cells': cells.length } as React.CSSProperties}
    >
      {cells.map(({ label, value, warn }) => (
        <div key={label} className="min-w-0 px-3 py-2">
          <p className="truncate text-xs text-muted-foreground">{label}</p>
          <p
            className={cn(
              'text-lg font-semibold tabular-nums',
              warn && 'text-amber-700 dark:text-amber-400',
            )}
          >
            {value}
          </p>
        </div>
      ))}
    </div>
  );
}
