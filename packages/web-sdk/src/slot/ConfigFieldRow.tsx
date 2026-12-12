/**
 * The layout of one setting in a config form, shared by the host's own
 * fields and the components plugins put in a `config.field.*` slot, so
 * every row of a form has the same padding, label and hint.
 */
import type { ReactNode } from 'react';

import { useTranslation } from '@/i18n';
import type { ConfigFieldSlotProps } from '@/slot/config-field-slot-props';
import {
  InheritedAnnotation,
  InheritedBadge,
} from '@/slot/InheritedFieldIndicators';
import { Label } from '@/ui/label';
import { WithTooltip } from '@/ui/tooltip';
import { cn } from '@/utils';

/**
 * How a field lays out: `inline` puts the control beside its label on wide
 * screens (a settings list), `switch` keeps a switch at the row's end on
 * every screen, `stacked` puts the control under its label, full width.
 */
export type ConfigFieldLayout = 'inline' | 'switch' | 'stacked';

/** The id of the control of the field at `path`, which its label names. */
export function configFieldId(path: readonly string[]): string {
  return `cfg-${path.join('-')}`;
}

/**
 * One setting: its label, what it means, whether it differs from the
 * default, and its control, laid out the same for every kind of field so
 * labels and controls line up down the form.
 */
export function ConfigFieldRow({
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
  layout: ConfigFieldLayout;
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
 * A group of settings shown as a section of its own, below a form's rows:
 * its title, what it means, and its fields.
 */
export function ConfigFieldGroup({
  label,
  description,
  indicator,
  children,
}: {
  label: string;
  description?: string;
  /** Beside the title: where the values come from, if not the defaults. */
  indicator?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="grid gap-2">
      <div className="grid gap-0.5">
        <h4 className="flex flex-wrap items-center gap-2 text-sm font-semibold">
          {label}
          {indicator}
        </h4>
        {description && (
          <p className="text-xs leading-relaxed text-muted-foreground">
            {description}
          </p>
        )}
      </div>
      {children}
    </section>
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

/** What marks a field beside its label: set here, or the scope it inherits from. */
export function ConfigFieldIndicator({
  field,
}: {
  field: Pick<
    ConfigFieldSlotProps,
    'isExplicitValue' | 'isDirty' | 'inheritedSource'
  >;
}) {
  if (field.isExplicitValue || field.isDirty) return <SetHereDot />;
  if (field.inheritedSource)
    return <InheritedBadge source={field.inheritedSource} />;
  return null;
}

/**
 * The row of a field a plugin draws itself: the host's label, description,
 * source mark and inheritance note around the plugin's own control, which
 * takes `configFieldId(field.path)` as its id so the label names it.
 */
export function ConfigField({
  field,
  layout = 'inline',
  description = field.description,
  hint,
  asGroup = false,
  children,
}: {
  /** The slot props the component received. */
  field: ConfigFieldSlotProps;
  layout?: ConfigFieldLayout;
  /** Shown under the label; the field's own description unless given. */
  description?: string;
  /** Under the control: what the chosen value means. */
  hint?: ReactNode;
  /** The control is several controls (cards, a list), not one input. */
  asGroup?: boolean;
  children: ReactNode;
}) {
  return (
    <ConfigFieldRow
      fieldId={configFieldId(field.path)}
      label={field.label}
      description={description}
      indicator={<ConfigFieldIndicator field={field} />}
      annotation={
        field.inheritedSource ? (
          <InheritedAnnotation
            source={field.inheritedSource}
            value={field.inheritedText ?? ''}
            isOverride={field.isExplicitValue || field.isDirty}
          />
        ) : null
      }
      layout={layout}
      asGroup={asGroup}
    >
      {children}
      {hint && (
        <p className="text-xs leading-relaxed text-muted-foreground">{hint}</p>
      )}
    </ConfigFieldRow>
  );
}
