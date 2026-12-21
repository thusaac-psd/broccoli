import { API_LIMITS } from '@broccoli/web-sdk/api';
import { Textarea } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import type { KeyboardEventHandler } from 'react';

/** A message textarea with its length counter and an optional hint. */
export function MessageField({
  value,
  onChange,
  placeholder,
  hint,
  disabled,
  className,
  onKeyDown,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  hint?: string;
  disabled?: boolean;
  className?: string;
  onKeyDown?: KeyboardEventHandler<HTMLTextAreaElement>;
}) {
  const length = value.trim().length;
  return (
    <div className="space-y-2">
      <Textarea
        aria-label={placeholder}
        placeholder={placeholder}
        className={cn('min-h-[150px]', className)}
        maxLength={API_LIMITS.messageMaxChars}
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={onKeyDown}
      />
      <div className="flex justify-between gap-4">
        <p className="text-xs text-muted-foreground">{hint}</p>
        <span
          className={cn(
            'shrink-0 text-xs tabular-nums',
            length > API_LIMITS.messageMaxChars
              ? 'text-destructive'
              : 'text-muted-foreground',
          )}
        >
          {`${length}/${API_LIMITS.messageMaxChars}`}
        </span>
      </div>
    </div>
  );
}
