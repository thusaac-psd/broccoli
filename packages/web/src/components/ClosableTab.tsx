import { WithTooltip } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { X } from 'lucide-react';

interface ClosableTabProps {
  label: string;
  active: boolean;
  onSelect: () => void;
  /** Without it the tab stays. */
  onClose?: () => void;
  closeLabel: string;
  className?: string;
}

/** A small tab whose close button shows while it is pointed at or focused. */
export function ClosableTab({
  label,
  active,
  onSelect,
  onClose,
  closeLabel,
  className,
}: ClosableTabProps) {
  return (
    <div
      className={cn(
        'group flex shrink-0 items-center border-b-2 text-xs font-medium whitespace-nowrap transition-colors',
        active
          ? 'border-primary text-foreground'
          : 'border-transparent text-muted-foreground hover:text-foreground hover:border-muted-foreground/30',
      )}
    >
      <button
        type="button"
        aria-pressed={active}
        onClick={onSelect}
        className={cn('px-3 py-1.5', onClose && 'pr-1', className)}
      >
        {label}
      </button>
      {onClose && (
        <WithTooltip content={closeLabel}>
          <button
            type="button"
            aria-label={closeLabel}
            onClick={onClose}
            className="self-stretch pr-2 pl-0.5 opacity-0 transition-opacity group-hover:opacity-100 hover:text-destructive focus-visible:opacity-100 pointer-coarse:opacity-100"
          >
            <X className="h-3 w-3" />
          </button>
        </WithTooltip>
      )}
    </div>
  );
}
