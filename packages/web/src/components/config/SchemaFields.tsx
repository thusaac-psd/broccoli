import { cn } from '@broccoli/web-sdk/utils';

import { SchemaField } from './SchemaField';
import type {
  ConfigScope,
  FieldProblem,
  InheritedConfig,
  JsonSchema,
  JsonSchemaProperty,
} from './types';

export function SchemaFields({
  schema,
  values,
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
  inNewItem = false,
  variant = 'list',
}: Readonly<{
  schema: JsonSchema;
  values: Record<string, unknown>;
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
  /** Whether these fields belong to an array item added since the form
   * loaded, whose secrets are none of a stored item's. */
  inNewItem?: boolean;
  /**
   * `list`: a bordered settings list, one row per field, with each group
   * of fields titled below it. `grid`: compact fields in two columns, as
   * inside an array item. `cells`: the controls alone, one per cell of the
   * table row that holds them.
   */
  variant?: 'list' | 'grid' | 'cells';
}>) {
  if (!schema.properties) return null;

  const entries = Object.entries(schema.properties);
  const field = (key: string, prop: JsonSchemaProperty) => (
    <SchemaField
      key={key}
      name={key}
      prop={prop}
      value={values[key]}
      rootValues={rootValues}
      path={[...path, key]}
      updateValue={updateValue}
      errors={errors}
      pluginId={pluginId}
      namespace={namespace}
      scope={scope}
      isExplicitValue={isExplicitValue}
      hasExplicitDescendant={hasExplicitDescendant}
      isDirty={isDirty}
      inherited={inherited}
      required={schema.required?.includes(key) ?? false}
      inNewItem={inNewItem}
      bare={variant === 'cells'}
      variant={variant === 'list' ? 'list' : 'grid'}
    />
  );

  if (variant === 'cells') {
    return <>{entries.map(([key, prop]) => field(key, prop))}</>;
  }

  if (variant === 'grid') {
    // Lists and wide fields take the whole width; the rest pair up.
    return (
      <div
        data-variant="grid"
        className="grid grid-cols-1 gap-x-4 gap-y-3 sm:grid-cols-2"
      >
        {entries.map(([key, prop]) => (
          <div
            key={key}
            className={cn('min-w-0', isWide(prop) && 'sm:col-span-2')}
          >
            {field(key, prop)}
          </div>
        ))}
      </div>
    );
  }

  // A settings list: plain fields as rows of one bordered list, then each
  // group of fields as a titled list of its own.
  const isGroup = (prop: JsonSchemaProperty) =>
    prop.type === 'object' &&
    prop.properties !== undefined &&
    prop.format !== 'blob-ref';
  const rows = entries.filter(([, prop]) => !isGroup(prop));
  const groups = entries.filter(([, prop]) => isGroup(prop));

  return (
    <div className="grid gap-6">
      {rows.length > 0 && (
        <div className="divide-y rounded-lg border bg-card">
          {rows.map(([key, prop]) => field(key, prop))}
        </div>
      )}
      {groups.map(([key, prop]) => field(key, prop))}
    </div>
  );
}

/** A field that takes a grid's whole width: a list, or one marked wide. */
function isWide(prop: JsonSchemaProperty): boolean {
  return (
    prop.type === 'array' ||
    (prop.type === 'object' && prop.format !== 'blob-ref') ||
    (prop['x-span'] != null && prop['x-span'] >= 2)
  );
}
