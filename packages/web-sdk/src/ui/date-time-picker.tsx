import { CalendarIcon, X } from 'lucide-react';
import * as React from 'react';

import { serverNow } from '@/api/server-clock';
import { formatDateTime, useTranslation } from '@/i18n';
import { Button } from '@/ui/button';
import { Calendar } from '@/ui/calendar';
import { Input } from '@/ui/input';
import { Popover, PopoverContent, PopoverTrigger } from '@/ui/popover';
import { cn } from '@/utils';

export interface DateTimePickerProps {
  value: Date | undefined;
  onChange: (date: Date | undefined) => void;
  placeholder?: string;
  disabled?: boolean;
  className?: string;
  /** The trigger's id, for a `<Label htmlFor>`. */
  id?: string;
  'aria-label'?: string;
}

function DateTimePicker({
  value,
  onChange,
  placeholder,
  disabled = false,
  className,
  id,
  'aria-label': ariaLabel,
}: DateTimePickerProps) {
  const { t, locale } = useTranslation();
  const [open, setOpen] = React.useState(false);

  function handleDateSelect(date: Date | undefined) {
    if (!date) {
      onChange(undefined);
      return;
    }
    const next = new Date(date);
    if (value) {
      next.setHours(value.getHours(), value.getMinutes(), 0, 0);
    } else {
      next.setHours(0, 0, 0, 0);
    }
    onChange(next);
  }

  function handleTimeChange(type: 'hours' | 'minutes', raw: string) {
    const num = parseInt(raw, 10);
    if (isNaN(num)) return;

    const base = value ? new Date(value) : new Date(serverNow());
    if (!value) {
      base.setSeconds(0, 0);
    }

    if (type === 'hours') {
      const clamped = Math.max(0, Math.min(23, num));
      base.setHours(clamped);
    } else {
      const clamped = Math.max(0, Math.min(59, num));
      base.setMinutes(clamped);
    }
    onChange(new Date(base));
  }

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          id={id}
          aria-label={ariaLabel}
          type="button"
          variant="outline"
          disabled={disabled}
          className={cn(
            'h-9 w-full justify-start px-3 text-left font-normal',
            !value && 'text-muted-foreground',
            className,
          )}
        >
          <CalendarIcon className="mr-2 h-4 w-4 shrink-0 opacity-60" />
          <span className="truncate">
            {value
              ? formatDateTime(value, locale)
              : (placeholder ?? t('dateTime.placeholder'))}
          </span>
        </Button>
      </PopoverTrigger>
      <PopoverContent className="w-auto p-0" align="start">
        <Calendar
          mode="single"
          selected={value}
          onSelect={handleDateSelect}
          defaultMonth={value}
        />
        <div className="flex items-center justify-between gap-3 border-t px-3 py-2.5">
          <div className="flex items-center gap-2">
            <span className="text-xs text-muted-foreground">
              {t('dateTime.time')}
            </span>
            <TimeSegment
              value={value ? value.getHours() : 0}
              max={23}
              onChange={(n) => handleTimeChange('hours', String(n))}
              aria-label={t('dateTime.hours')}
            />
            <span className="text-xs font-medium text-muted-foreground">:</span>
            <TimeSegment
              value={value ? value.getMinutes() : 0}
              max={59}
              onChange={(n) => handleTimeChange('minutes', String(n))}
              aria-label={t('dateTime.minutes')}
            />
          </div>

          {value && (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                onChange(undefined);
                setOpen(false);
              }}
              className="h-7 px-2 text-xs text-destructive hover:text-destructive hover:bg-destructive/10"
            >
              <X className="h-3 w-3 mr-1" />
              {t('dateTime.clear')}
            </Button>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
DateTimePicker.displayName = 'DateTimePicker';

/**
 * One two-digit part of a time (hours or minutes): typed, or stepped with the
 * arrow keys and the wheel, wrapping at `max`. It commits as soon as the
 * typed text is a number, so there is no browser spinner to fight.
 */
function TimeSegment({
  value,
  max,
  onChange,
  'aria-label': label,
}: {
  value: number;
  max: number;
  onChange: (value: number) => void;
  'aria-label': string;
}) {
  const [text, setText] = React.useState<string | null>(null);
  const shown = text ?? String(value).padStart(2, '0');
  const step = (by: number) => onChange((value + by + max + 1) % (max + 1));
  return (
    <Input
      inputMode="numeric"
      maxLength={2}
      value={shown}
      aria-label={label}
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => {
        const raw = e.target.value.replace(/\D/g, '');
        setText(raw);
        const n = parseInt(raw, 10);
        if (!isNaN(n)) onChange(Math.min(max, n));
      }}
      onBlur={() => setText(null)}
      onKeyDown={(e) => {
        if (e.key === 'ArrowUp') {
          e.preventDefault();
          setText(null);
          step(1);
        } else if (e.key === 'ArrowDown') {
          e.preventDefault();
          setText(null);
          step(-1);
        }
      }}
      className="h-8 w-11 px-1 text-center font-mono text-sm tabular-nums"
    />
  );
}

export { DateTimePicker };
