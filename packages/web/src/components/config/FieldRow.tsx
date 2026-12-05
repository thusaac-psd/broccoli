import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Label, WithTooltip } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import type { ReactNode } from 'react';

/**
 * How a field lays out: `inline` puts the control beside its label on wide
 * screens (a settings list), `switch` keeps a switch at the row's end on
 * every screen, `stacked` puts the control under its label, full width.
 */
export type FieldLayout = 'inline' | 'switch' | 'stacked';

/**
 * One setting: its label, what it means, whether it differs from the
 * default, and its control, laid out the same for every kind of field so
 * labels and controls line up down the form.
 */
export function FieldRow({
  fieldId,
  label,
  description,
  indicator,
  annotation,
  error,
  layout,
  asGroup = false,
  children,
}: {
  fieldId: string;
  label: string;
  description?: string;
  /** Beside the label: where the value comes from, if not the default. */
  indicator?: ReactNode;
  /** Under the control: what the value overrides or inherits. */
  annotation?: ReactNode;
  error?: ReactNode;
  layout: FieldLayout;
  /** The control is a group of fields (a list), not one labelled input. */
  asGroup?: boolean;
  children: ReactNode;
}) {
  const heading = (
    <div className="grid min-w-0 gap-1">
      <div className="flex min-h-5 flex-wrap items-center gap-x-2 gap-y-1">
        {asGroup ? (
          <span id={`${fieldId}-label`} className="text-sm font-medium">
            {label}
          </span>
        ) : (
          <Label htmlFor={fieldId} className="leading-5">
            {label}
          </Label>
        )}
        {indicator}
      </div>
      {description && (
        <p
          id={`${fieldId}-hint`}
          className="text-xs leading-relaxed text-muted-foreground"
        >
          {description}
        </p>
      )}
    </div>
  );

  if (layout === 'switch') {
    return (
      <div className="flex items-start justify-between gap-4 px-4 py-3 [[data-variant=grid]_&]:px-0 [[data-variant=grid]_&]:py-0">
        <div className="grid min-w-0 gap-1">
          {heading}
          {error}
          {annotation}
        </div>
        <div className="flex h-5 shrink-0 items-center">{children}</div>
      </div>
    );
  }

  return (
    <div
      role={asGroup ? 'group' : undefined}
      aria-labelledby={asGroup ? `${fieldId}-label` : undefined}
      className={cn(
        'grid gap-x-6 gap-y-2 px-4 py-3 [[data-variant=grid]_&]:px-0 [[data-variant=grid]_&]:py-0',
        layout === 'inline' &&
          'sm:grid-cols-[minmax(0,1fr)_minmax(0,20rem)] sm:items-start',
      )}
    >
      {heading}
      <div className="grid min-w-0 gap-1">
        {children}
        {error}
        {annotation}
      </div>
    </div>
  );
}

/**
 * A small dot beside a label: the value is set at this scope rather than
 * inherited or left at its default.
 */
export function SetHereDot() {
  const { t } = useTranslation();
  return (
    <WithTooltip content={t('config.setHere')}>
      <span
        role="img"
        aria-label={t('config.setHere')}
        className="inline-block h-1.5 w-1.5 shrink-0 rounded-full bg-primary"
      />
    </WithTooltip>
  );
}
