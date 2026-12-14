import { ChevronDown, ChevronUp } from 'lucide-react';
import * as React from 'react';

import { useTranslation } from '@/i18n';
import { WithTooltip } from '@/ui/tooltip';
import { cn } from '@/utils';

export interface NumberInputProps {
  value: number | undefined;
  /** Called with the committed number, or `undefined` when emptied. */
  onChange: (value: number | undefined) => void;
  min?: number;
  max?: number;
  integer?: boolean;
  step?: number;
  /** Decimal places shown once the field loses focus. */
  precision?: number;
  /** A unit shown at the end of the field, such as "ms" or "MB". */
  unit?: string;
  id?: string;
  placeholder?: string;
  disabled?: boolean;
  className?: string;
  'aria-label'?: string;
  'aria-describedby'?: string;
}

/**
 * A number field: typed freely, committed (clamped to `min`/`max`) on blur or
 * Enter, stepped with the arrow keys or its own buttons. It replaces the
 * browser's `type="number"` field, whose spinner, wheel scrolling and
 * half-typed values differ from browser to browser.
 */
function NumberInput({
  value,
  onChange,
  min,
  max,
  integer = false,
  step: stepProp,
  precision,
  unit,
  id,
  placeholder,
  disabled = false,
  className,
  'aria-label': ariaLabel,
  'aria-describedby': describedBy,
}: NumberInputProps) {
  const { t } = useTranslation();
  const format = React.useCallback(
    (n: number | undefined) =>
      n === undefined
        ? ''
        : precision !== undefined
          ? n.toFixed(precision)
          : String(n),
    [precision],
  );
  const [text, setText] = React.useState(() => format(value));
  const [focused, setFocused] = React.useState(false);

  React.useEffect(() => {
    if (!focused) setText(format(value));
  }, [value, focused, format]);

  const step = stepProp ?? (integer ? 1 : 0.1);

  const clamp = (n: number) => {
    let v = n;
    if (min !== undefined) v = Math.max(min, v);
    if (max !== undefined) v = Math.min(max, v);
    return v;
  };

  // The number typed in `raw`, `null` for an empty field, `NaN` for text that
  // is not one.
  const parse = (raw: string): number | null => {
    const trimmed = raw.trim();
    if (trimmed === '' || trimmed === '-') return null;
    return integer ? Number.parseInt(trimmed, 10) : Number.parseFloat(trimmed);
  };

  const commit = (raw: string) => {
    const parsed = parse(raw);
    if (parsed === null) {
      // Leaving a field that was already unset is no edit: an inherited
      // value keeps showing as the placeholder and the form stays clean.
      if (value !== undefined) onChange(undefined);
      setText('');
      return;
    }
    if (Number.isNaN(parsed)) {
      setText(format(value));
      return;
    }
    const clamped = clamp(parsed);
    const final = integer ? Math.round(clamped) : clamped;
    if (final !== value) onChange(final);
    setText(format(final));
  };

  const increment = (delta: number) => {
    // Step from what is typed, which may not be committed yet.
    const typed = parse(text);
    const base =
      typed !== null && !Number.isNaN(typed) ? typed : (value ?? min ?? 0);
    const next = clamp(
      integer
        ? Math.round(base + delta)
        : Math.round((base + delta) * 1e10) / 1e10,
    );
    onChange(next);
    setText(format(next));
  };

  const accepts = (raw: string) =>
    integer
      ? raw === '' || raw === '-' || /^-?\d*$/.test(raw)
      : raw === '' ||
        raw === '-' ||
        raw === '.' ||
        /^-?\d*\.?\d*(?:[eE][-+]?\d*)?$/.test(raw);

  const atMin = min !== undefined && value !== undefined && value <= min;
  const atMax = max !== undefined && value !== undefined && value >= max;

  return (
    <div
      className={cn(
        'group flex h-9 w-full items-stretch overflow-hidden rounded-md border border-input bg-transparent shadow-xs transition-colors focus-within:ring-1 focus-within:ring-ring',
        disabled && 'cursor-not-allowed opacity-50',
        className,
      )}
    >
      <input
        id={id}
        type="text"
        // A typed field stepped with the arrow keys is a spinbutton, which
        // also lets the value range be announced.
        role="spinbutton"
        inputMode={integer ? 'numeric' : 'decimal'}
        value={text}
        disabled={disabled}
        aria-label={ariaLabel}
        aria-describedby={describedBy}
        aria-valuemin={min}
        aria-valuemax={max}
        aria-valuenow={value}
        placeholder={placeholder}
        onChange={(e) => {
          if (accepts(e.target.value)) setText(e.target.value);
        }}
        onFocus={() => setFocused(true)}
        onBlur={(e) => {
          setFocused(false);
          commit(e.target.value);
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowUp') {
            e.preventDefault();
            increment(step);
          } else if (e.key === 'ArrowDown') {
            e.preventDefault();
            increment(-step);
          } else if (e.key === 'Enter') {
            commit(e.currentTarget.value);
          }
        }}
        className="min-w-0 flex-1 bg-transparent px-3 text-sm tabular-nums outline-hidden placeholder:text-muted-foreground disabled:cursor-not-allowed"
      />
      {unit && (
        <span className="flex select-none items-center pr-2 text-xs text-muted-foreground">
          {unit}
        </span>
      )}
      <div className="flex w-7 shrink-0 flex-col border-l border-input">
        <WithTooltip content={t('common.increase')}>
          <button
            type="button"
            tabIndex={-1}
            aria-label={t('common.increase')}
            disabled={disabled || atMax}
            onClick={() => increment(step)}
            className="flex flex-1 items-center justify-center text-muted-foreground transition-colors hover:bg-accent hover:text-accent-foreground disabled:pointer-events-none disabled:opacity-40"
          >
            <ChevronUp className="h-3 w-3" />
          </button>
        </WithTooltip>
        <WithTooltip content={t('common.decrease')}>
          <button
            type="button"
            tabIndex={-1}
            aria-label={t('common.decrease')}
            disabled={disabled || atMin}
            onClick={() => increment(-step)}
            className="flex flex-1 items-center justify-center border-t border-input text-muted-foreground transition-colors hover:bg-accent hover:text-accent-foreground disabled:pointer-events-none disabled:opacity-40"
          >
            <ChevronDown className="h-3 w-3" />
          </button>
        </WithTooltip>
      </div>
    </div>
  );
}

export { NumberInput };
