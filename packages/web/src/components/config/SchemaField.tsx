import {
  pluginKeys,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { configSourceName } from '@broccoli/web-sdk/plugin';
import {
  InheritedAnnotation,
  InheritedBadge,
  inheritedValueOf,
  Slot,
} from '@broccoli/web-sdk/slot';
import {
  Button,
  InfoTip,
  Input,
  NumberInput,
  numberRangeText,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ArrowDown, ArrowUp, Plus, Trash2 } from 'lucide-react';
import { type CSSProperties, type ReactNode, use } from 'react';

import { BlobRefField } from './BlobRefField';
import { FieldError } from './FieldError';
import { type FieldLayout, FieldRow, SetHereDot } from './FieldRow';
import { SchemaFields } from './SchemaFields';
import { StoredValues } from './stored-values';
import { isTextFiles } from './text-files';
import { TextFilesField } from './TextFilesField';
import type {
  ConfigScope,
  FieldProblem,
  InheritedConfig,
  JsonSchemaProperty,
} from './types';
import {
  CLEAR_SECRET_MARKER,
  defaultForType,
  defaultText,
  isClearMarker,
  isNewItem,
  isSecretRef,
  storedRef,
  valueText,
} from './utils';

export function SchemaField({
  name,
  prop,
  value,
  rootValues,
  path,
  updateValue,
  errors,
  pluginId,
  namespace,
  scope,
  isExplicitValue,
  hasExplicitDescendant,
  isDirty,
  inherited,
  itemLabel,
  required = false,
  inNewItem = false,
  bare = false,
  variant = 'list',
}: Readonly<{
  name: string;
  prop: JsonSchemaProperty;
  value: unknown;
  rootValues: Record<string, unknown>;
  path: string[];
  updateValue: (path: string[], value: unknown) => void;
  errors: Record<string, FieldProblem>;
  pluginId?: string;
  namespace?: string;
  scope?: ConfigScope;
  isExplicitValue: (path: string[]) => boolean;
  hasExplicitDescendant: (path: string[]) => boolean;
  isDirty?: (path: string[]) => boolean;
  inherited?: InheritedConfig;
  /**
   * The name of an array item, which an item shows in place of the array's
   * title and description: its key field's value, or its number.
   */
  itemLabel?: string;
  /** Whether the object that holds this field requires it. */
  required?: boolean;
  /**
   * Whether the field belongs to an array item added (or re-keyed) since the
   * form loaded: a secret of it has no stored value to keep.
   */
  inNewItem?: boolean;
  /**
   * The control alone, labelled for screen readers only: a cell of an array
   * shown as a table, whose column header names it.
   */
  bare?: boolean;
  /**
   * How the field lays out: a row of a settings list (label beside the
   * control), or a compact field in a grid (label above it), as inside an
   * array item.
   */
  variant?: 'list' | 'grid';
}>) {
  const { t } = useTranslation();
  const pluginText = usePluginText();
  const itemName = useItemName();
  // The ref the stored secret of this field's own item reads as, found by
  // the item's identity, so emptying the input or keeping it sends that ref
  // back however the rows moved.
  const stored = use(StoredValues);
  const kept = prop.writeOnly ? storedRef(stored, rootValues, path) : null;
  const shownRef = isSecretRef(value) ? value.$secret : null;
  const words = { yes: t('config.yes'), no: t('config.no') };
  // An option of an enum reads as its title, in the plugin's pack.
  const optionText = (option: unknown) => {
    const index = prop.enum?.indexOf(option) ?? -1;
    const plain =
      (index >= 0 ? prop['x-enum-titles']?.[index] : undefined) ??
      valueText(option, words) ??
      String(option);
    return pluginId && namespace
      ? pluginText(
          pluginKeys.configOption(pluginId, namespace, path, String(option)),
          plain,
        )
      : plain;
  };
  const say = (shown: unknown) =>
    prop.enum?.includes(shown) ? optionText(shown) : valueText(shown, words);
  const fieldId = `cfg-${path.join('-')}`;
  // A plugin can name its fields in its own translation pack.
  const label =
    itemLabel ??
    (pluginId && namespace
      ? pluginText(
          pluginKeys.configField(pluginId, namespace, path, 'title'),
          prop.title ?? name,
        )
      : (prop.title ?? name));
  const description =
    itemLabel !== undefined
      ? undefined
      : pluginId && namespace
        ? pluginText(
            pluginKeys.configField(pluginId, namespace, path, 'description'),
            prop.description,
          )
        : prop.description;
  const unit =
    pluginId && namespace && prop['x-unit']
      ? pluginText(
          pluginKeys.configField(pluginId, namespace, path, 'unit'),
          prop['x-unit'],
        )
      : prop['x-unit'];
  const dotPath = path.join('.');
  const error = errors[dotPath];
  const isFieldExplicit = isExplicitValue(path);
  const hasFieldOverride = hasExplicitDescendant(path);
  const isFieldDirty = isDirty?.(path) ?? false;

  // The server says where each top-level field comes from.
  const inheritedValue =
    path.length === 1 ? inheritedValueOf(path[0], inherited) : null;
  const inheritedResult = inheritedValue && {
    value: inheritedValue.value,
    // A value from a scope the viewer may not read is shown as withheld.
    display: inheritedValue.withheld
      ? t('config.withheldValue')
      : (say(inheritedValue.value) ?? ''),
    source: configSourceName(inheritedValue.source, t),
  };
  const showAsPlaceholder = !isFieldExplicit && !isFieldDirty;
  // What an unset field shows, for every kind of field: the value it
  // inherits, else its default.
  const unsetText = showAsPlaceholder
    ? (inheritedResult?.display ?? defaultText(prop, path, say, inherited))
    : undefined;

  // Only what differs from the plain default is marked: a value set at
  // this scope, or one inherited from a narrower level than the defaults.
  const badge = (() => {
    if (isFieldExplicit || isFieldDirty) return <SetHereDot />;
    if (inheritedResult)
      return <InheritedBadge source={inheritedResult.source} />;
    return null;
  })();

  const annotation = (() => {
    if (!inheritedResult) return null;
    return (
      <InheritedAnnotation
        source={inheritedResult.source}
        value={inheritedResult.display}
        isOverride={isFieldExplicit || isFieldDirty}
      />
    );
  })();

  const slotName =
    pluginId && namespace
      ? `config.field.${pluginId}.${namespace}.${path.join('.')}`
      : undefined;

  const defaultField = renderField();

  if (slotName) {
    return (
      <Slot
        name={slotName}
        className={bare ? 'contents' : 'grid'}
        slotProps={{
          value,
          label,
          description,
          schema: prop,
          onChange: (v: unknown) => updateValue(path, v),
          formValues: rootValues,
          setFieldValue: (fieldPath: string[], fieldValue: unknown) =>
            updateValue(fieldPath, fieldValue),
          path,
          scope,
          isExplicitValue: isFieldExplicit,
          hasExplicitDescendant: hasFieldOverride,
          isDirty: isFieldDirty,
          inherited,
          showAsPlaceholder,
          inheritedValue: inheritedResult?.value,
          inheritedSource: inheritedResult?.source,
        }}
      >
        {defaultField}
      </Slot>
    );
  }

  return defaultField;

  function row(control: ReactNode, layout: FieldLayout) {
    if (bare) {
      return (
        <div className="grid min-w-0 gap-1">
          <span className="text-xs text-muted-foreground sm:hidden">
            {label}
          </span>
          {control}
          <FieldError problem={error} />
        </div>
      );
    }
    return (
      <FieldRow
        fieldId={fieldId}
        label={label}
        description={description}
        indicator={badge}
        annotation={annotation}
        error={<FieldError problem={error} />}
        layout={variant === 'grid' && layout === 'inline' ? 'stacked' : layout}
      >
        {control}
      </FieldRow>
    );
  }

  function renderField() {
    // Blob ref -> file upload widget
    if (prop.type === 'object' && prop.format === 'blob-ref') {
      return (
        <div className={cn(variant === 'list' && 'px-4 py-3')}>
          <BlobRefField
            label={label}
            description={description}
            value={value as { filename: string; hash: string } | undefined}
            onChange={(v) => updateValue(path, v)}
            isExplicit={isFieldExplicit}
          />
        </div>
      );
    }

    // Array of text files -> files to drop or pick
    if (isTextFiles(prop)) {
      return (
        <div className={cn(variant === 'list' && 'px-4 py-3')}>
          <TextFilesField
            label={label}
            description={description}
            value={value}
            onChange={(files) => updateValue(path, files)}
            badge={hasFieldOverride ? <SetHereDot /> : null}
            error={error}
            itemError={(i) =>
              errors[`${dotPath}.${i}.filename`] ??
              errors[`${dotPath}.${i}.content`] ??
              errors[`${dotPath}.${i}`]
            }
          />
        </div>
      );
    }

    // Object -> a titled group of its own fields
    if (prop.type === 'object' && prop.properties) {
      const objValue =
        value && typeof value === 'object'
          ? (value as Record<string, unknown>)
          : {};
      const fields = (
        <SchemaFields
          variant={bare ? 'cells' : variant}
          schema={{
            type: 'object' as const,
            properties: prop.properties,
            required: prop.required,
          }}
          values={objValue}
          rootValues={rootValues}
          path={path}
          updateValue={updateValue}
          errors={errors}
          pluginId={pluginId}
          namespace={namespace}
          scope={scope}
          isExplicitValue={isExplicitValue}
          hasExplicitDescendant={hasExplicitDescendant}
          isDirty={isDirty}
          inherited={inherited}
          inNewItem={inNewItem}
        />
      );
      if (itemLabel !== undefined || bare) return fields;
      return (
        <section className="grid gap-2">
          <div className="grid gap-0.5">
            <h4 className="flex items-center gap-2 text-sm font-semibold">
              {label}
              {hasFieldOverride && <SetHereDot />}
            </h4>
            {description && (
              <p className="text-xs leading-relaxed text-muted-foreground">
                {description}
              </p>
            )}
          </div>
          {fields}
        </section>
      );
    }

    // Boolean -> a switch at the end of the row
    if (prop.type === 'boolean') {
      const control = (
        <Switch
          id={fieldId}
          aria-label={bare ? label : undefined}
          checked={Boolean(value)}
          onCheckedChange={(v) => updateValue(path, v)}
        />
      );
      return bare ? (
        <div className="flex h-9 items-center">{control}</div>
      ) : (
        row(control, 'switch')
      );
    }

    // Enum -> the app's select
    if ((prop.type === 'string' || prop.type === undefined) && prop.enum) {
      const current =
        showAsPlaceholder || typeof value !== 'string' ? undefined : value;
      return row(
        <Select
          value={current ?? ''}
          onValueChange={(v) => updateValue(path, v)}
        >
          <SelectTrigger
            id={fieldId}
            aria-label={bare ? label : undefined}
            className="w-full"
          >
            <SelectValue placeholder={unsetText} />
          </SelectTrigger>
          <SelectContent>
            {prop.enum.map((opt) => (
              <SelectItem key={String(opt)} value={String(opt)}>
                {optionText(opt)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>,
        'inline',
      );
    }

    // Number / integer -> the app's number field
    if (prop.type === 'number' || prop.type === 'integer') {
      const range = numberRangeText(prop.minimum, prop.maximum);
      return row(
        <WithTooltip content={range && t('config.range', { range })}>
          <div>
            <NumberInput
              id={fieldId}
              aria-label={bare ? label : undefined}
              value={
                showAsPlaceholder
                  ? undefined
                  : typeof value === 'number'
                    ? value
                    : undefined
              }
              onChange={(v) => updateValue(path, v)}
              min={prop.minimum}
              max={prop.maximum}
              integer={prop.type === 'integer'}
              step={prop.multipleOf}
              precision={prop['x-precision']}
              unit={unit}
              placeholder={unsetText}
            />
          </div>
        </WithTooltip>,
        'inline',
      );
    }

    // Array (generic)
    if (prop.type === 'array' && prop.items) {
      return renderArray(prop.items);
    }

    // Default: string input. A secret is never read back: a stored one
    // reads as its ref, which an empty input writes back to keep it.
    // Clearing it sends the explicit marker.
    {
      const secret = prop.writeOnly === true;
      // A stored secret reads as its ref; one of an item added or renamed
      // since the form loaded has no stored value, whatever it holds.
      const keeps = secret && !inNewItem && kept !== null;
      const clearing = secret && isClearMarker(value);
      const stringPlaceholder = clearing
        ? t('config.secretCleared')
        : keeps
          ? t('config.secretKept')
          : unsetText;

      return row(
        <div className="flex gap-2">
          <Input
            id={fieldId}
            aria-label={bare ? label : undefined}
            // A secret its object requires with none stored to keep is
            // entered before the form saves; the form's own validation
            // says so, so the browser's is not asked.
            aria-required={secret && required === true && !keeps}
            value={
              showAsPlaceholder ? '' : typeof value === 'string' ? value : ''
            }
            onChange={(e) =>
              updateValue(
                path,
                secret && e.target.value === ''
                  ? keeps
                    ? kept
                    : null
                  : e.target.value,
              )
            }
            type={secret ? 'password' : undefined}
            autoComplete={secret ? 'off' : undefined}
            placeholder={stringPlaceholder}
            minLength={prop.minLength}
            maxLength={prop.maxLength}
          />
          {/* A secret its item requires is replaced, never cleared. */}
          {keeps && shownRef !== null && !required && (
            <Button
              type="button"
              variant="outline"
              className="shrink-0"
              onClick={() => updateValue(path, { ...CLEAR_SECRET_MARKER })}
            >
              {t('config.clearSecret')}
            </Button>
          )}
          {clearing && (
            <Button
              type="button"
              variant="outline"
              className="shrink-0"
              onClick={() => updateValue(path, keeps ? kept : null)}
            >
              {t('config.keepSecret')}
            </Button>
          )}
        </div>,
        prop['x-span'] != null && prop['x-span'] >= 2 ? 'stacked' : 'inline',
      );
    }
  }

  function renderArray(itemProp: JsonSchemaProperty) {
    const items = Array.isArray(value) ? (value as unknown[]) : [];
    const isNestedArray = itemProp.type === 'array';
    const addLabel = isNestedArray
      ? t('plugins.config.addRow')
      : t('plugins.config.addItem');
    const columns = tableColumns(itemProp);
    const isObjectItems = itemProp.type === 'object' && !!itemProp.properties;

    const child = (item: unknown, i: number, asCell: boolean) => (
      <SchemaField
        name={String(i)}
        prop={itemProp}
        value={item}
        rootValues={rootValues}
        path={[...path, String(i)]}
        updateValue={updateValue}
        errors={errors}
        pluginId={pluginId}
        namespace={namespace}
        scope={scope}
        isExplicitValue={isExplicitValue}
        hasExplicitDescendant={hasExplicitDescendant}
        isDirty={isDirty}
        inherited={inherited}
        itemLabel={itemName(item, prop['x-key'], i)}
        inNewItem={inNewItem || isNewItem(item, prop['x-key'])}
        bare={asCell}
        variant="grid"
      />
    );

    // An item moves with everything it holds, its secrets too: the server
    // matches a kept secret to its item by key.
    const actions = (i: number, name: string) => (
      <div className="flex shrink-0 items-center">
        <ItemAction
          label={t('config.moveUp')}
          disabled={i === 0}
          onClick={() => updateValue(path, swapped(items, i - 1, i))}
        >
          <ArrowUp className="h-3.5 w-3.5" />
        </ItemAction>
        <ItemAction
          label={t('config.moveDown')}
          disabled={i === items.length - 1}
          onClick={() => updateValue(path, swapped(items, i, i + 1))}
        >
          <ArrowDown className="h-3.5 w-3.5" />
        </ItemAction>
        <ItemAction
          label={t('config.removeItem', { name })}
          destructive
          onClick={() =>
            updateValue(
              path,
              items.filter((_, j) => j !== i),
            )
          }
        >
          <Trash2 className="h-3.5 w-3.5" />
        </ItemAction>
      </div>
    );

    const add = (
      <Button
        type="button"
        variant="outline"
        size="sm"
        className="w-fit"
        onClick={() => updateValue(path, [...items, defaultForType(itemProp)])}
      >
        <Plus className="mr-1.5 h-3.5 w-3.5" />
        {addLabel}
      </Button>
    );

    let list: ReactNode;
    if (items.length === 0) {
      list = (
        <p className="rounded-md border border-dashed px-3 py-3 text-center text-xs text-muted-foreground">
          {t('config.emptyList')}
        </p>
      );
    } else if (columns) {
      // Items of a few plain fields: one row each, under one header.
      const grid = {
        gridTemplateColumns: `repeat(${columns.length}, minmax(0, 1fr)) auto`,
      };
      list = (
        <div className="overflow-hidden rounded-md border">
          <div
            className="hidden items-center gap-3 border-b bg-muted/40 px-3 py-2 text-xs font-medium text-muted-foreground sm:grid"
            style={grid}
          >
            {columns.map(([key, column]) => (
              <ColumnHeader
                key={key}
                pluginId={pluginId}
                namespace={namespace}
                path={[...path, '0', key]}
                column={column}
                name={key}
              />
            ))}
            <span className="w-24" aria-hidden />
          </div>
          <ul className="divide-y">
            {items.map((item, i) => (
              <li
                key={String(i)}
                className="grid grid-cols-1 items-start gap-3 px-3 py-2.5 sm:[grid-template-columns:var(--cols)]"
                style={{ '--cols': grid.gridTemplateColumns } as CSSProperties}
              >
                {child(item, i, true)}
                <div className="flex justify-end sm:pt-0.5">
                  {actions(i, itemName(item, prop['x-key'], i))}
                </div>
              </li>
            ))}
          </ul>
        </div>
      );
    } else if (isObjectItems) {
      list = (
        <ul className="divide-y overflow-hidden rounded-md border">
          {items.map((item, i) => {
            const name = itemName(item, prop['x-key'], i);
            return (
              <li key={String(i)} className="grid gap-3 px-3 py-3">
                <div className="flex items-center justify-between gap-2">
                  <h5 className="truncate text-sm font-medium">{name}</h5>
                  {actions(i, name)}
                </div>
                {child(item, i, false)}
              </li>
            );
          })}
        </ul>
      );
    } else {
      list = (
        <ul className="grid gap-2">
          {items.map((item, i) => (
            <li key={String(i)} className="flex items-start gap-2">
              <div className="min-w-0 flex-1">{child(item, i, true)}</div>
              {actions(i, itemName(item, prop['x-key'], i))}
            </li>
          ))}
        </ul>
      );
    }

    const body = (
      <div className="grid gap-2">
        {list}
        {add}
        <FieldError problem={error} />
      </div>
    );
    if (bare) return body;
    return (
      <FieldRow
        fieldId={fieldId}
        label={label}
        description={description}
        indicator={hasFieldOverride ? <SetHereDot /> : null}
        layout="stacked"
        asGroup
      >
        {body}
      </FieldRow>
    );
  }
}

/** One of an array item's actions: an icon button named by its tooltip. */
function ItemAction({
  label,
  disabled,
  destructive,
  onClick,
  children,
}: {
  label: string;
  disabled?: boolean;
  destructive?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <WithTooltip content={label}>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        aria-label={label}
        disabled={disabled}
        onClick={onClick}
        className={cn(
          'h-8 w-8 text-muted-foreground',
          destructive && 'hover:bg-destructive/10 hover:text-destructive',
        )}
      >
        {children}
      </Button>
    </WithTooltip>
  );
}

/** A column of an array shown as a table: its title, its description on hover. */
function ColumnHeader({
  pluginId,
  namespace,
  path,
  column,
  name,
}: {
  pluginId?: string;
  namespace?: string;
  path: string[];
  column: JsonSchemaProperty;
  name: string;
}) {
  const { t } = useTranslation();
  const pluginText = usePluginText();
  // A column's text is keyed like any item field's, under the first item.
  const title =
    pluginId && namespace
      ? pluginText(
          pluginKeys.configField(pluginId, namespace, path, 'title'),
          column.title ?? name,
        )
      : (column.title ?? name);
  const description =
    pluginId && namespace
      ? pluginText(
          pluginKeys.configField(pluginId, namespace, path, 'description'),
          column.description,
        )
      : column.description;
  return (
    <span className="flex min-w-0 items-center gap-1">
      <span className="truncate">{title}</span>
      {description && (
        <InfoTip label={t('config.aboutField', { name: title })}>
          {description}
        </InfoTip>
      )}
    </span>
  );
}

/**
 * The columns of an array whose items are objects of at most four plain
 * fields (text, number, choice or switch), which read best as a table; null
 * for any other array.
 */
function tableColumns(
  itemProp: JsonSchemaProperty,
): [string, JsonSchemaProperty][] | null {
  if (itemProp.type !== 'object' || !itemProp.properties) return null;
  const entries = Object.entries(itemProp.properties);
  if (entries.length === 0 || entries.length > 4) return null;
  const plain = entries.every(
    ([, p]) =>
      p.type === 'string' ||
      p.type === 'number' ||
      p.type === 'integer' ||
      p.type === 'boolean' ||
      (p.type === undefined && p.enum !== undefined),
  );
  return plain && !entries.some(([, p]) => p.format === 'blob-ref')
    ? entries
    : null;
}

/**
 * What an array item is called: the value of its array's key field, or
 * "Item N" when it has none yet.
 */
function useItemName() {
  const { t } = useTranslation();
  return (item: unknown, key: string | undefined, index: number) => {
    const named =
      key && item && typeof item === 'object'
        ? (item as Record<string, unknown>)[key]
        : undefined;
    return typeof named === 'string' && named !== ''
      ? named
      : t('config.itemNumber', { n: index + 1 });
  };
}

/** `items` with the items at `a` and `b` swapped. */
function swapped<T>(items: readonly T[], a: number, b: number): T[] {
  const next = [...items];
  [next[a], next[b]] = [next[b], next[a]];
  return next;
}
