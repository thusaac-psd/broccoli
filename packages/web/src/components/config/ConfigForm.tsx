import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useAsyncSubmit } from '@broccoli/web-sdk/hooks';
import {
  pluginKeys,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import type { PluginDetail } from '@broccoli/web-sdk/plugin';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  Button,
  SheetFooter,
  ShowMoreList,
  toast,
  useConfirmDialog,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { Info, RotateCcw, Trash2 } from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';

import { RecordLoader } from '@/components/RecordLoader';
import { useSavedJudgingToast } from '@/features/submission/hooks/use-saved-judging-toast';

import { configIds } from './queries';
import { SchemaFields } from './SchemaFields';
import { StoredValues } from './stored-values';
import type {
  ConfigScope,
  FieldProblem,
  InheritedConfig,
  JsonSchema,
} from './types';
import { useUnsavedEdits } from './unsaved-edits';
import { useFieldName } from './use-field-name';
import { useFieldProblemText } from './use-field-problem-text';
import {
  deepMerge,
  extractDefaults,
  forgetStoredSecrets,
  forWrite,
  hasOwnDescendantValue,
  hasOwnValueAtPath,
  markSaved,
  notStoredSecrets,
  serverFieldErrors,
  setAtPath,
  unmarked,
  validateAll,
} from './utils';

type ConfigSchemaResponse = PluginDetail['config_schemas'][number];

export interface ConfigFormProps {
  schema: ConfigSchemaResponse;
  open: boolean;
  pluginId?: string;
  scope?: ConfigScope;
  inherited?: InheritedConfig;
  getConfig: () => Promise<Record<string, unknown>>;
  /** Writes `config`, answering the stored config as the server shows it
   * (each set secret its ref) or the error. */
  putConfig: (
    config: Record<string, unknown>,
  ) => Promise<{ error?: unknown; config?: Record<string, unknown> }>;
  deleteConfig: () => Promise<{ error?: unknown }>;
}

/** A user's edit of one field: the value now at `path`. */
interface FieldEdit {
  path: string[];
  value: unknown;
}

export function ConfigForm(props: ConfigFormProps) {
  const { schema, open, pluginId, scope, getConfig } = props;
  if (!open) return null;
  return (
    <RecordLoader
      key={`${pluginId ?? ''}:${schema.namespace}:${JSON.stringify(scope)}`}
      queryKey={['config-form', pluginId, schema.namespace, scope]}
      queryFn={() =>
        getConfig().catch((err: unknown) => {
          // Nothing stored yet: the form starts from the defaults.
          if ((err as { code?: unknown } | null)?.code === 'NOT_FOUND') {
            return {};
          }
          throw err;
        })
      }
    >
      {(stored) => <ConfigFormFields {...props} initialStored={stored} />}
    </RecordLoader>
  );
}

function ConfigFormFields({
  schema,
  pluginId,
  scope,
  inherited,
  initialStored,
  putConfig,
  deleteConfig,
}: ConfigFormProps & { initialStored: Record<string, unknown> }) {
  const announceChange = useAnnounceChange();
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const toastSaved = useSavedJudgingToast();
  const [confirm, confirmDialog] = useConfirmDialog();
  const problemText = useFieldProblemText();
  const pluginText = usePluginText();
  const jsonSchema = schema.json_schema as JsonSchema;
  const schemaDefaults = useMemo(
    () => extractDefaults(jsonSchema),
    [jsonSchema],
  );

  // What the scope shows where it stores nothing: what it inherits, as the
  // server resolved it, else (the plugin-wide scope) the schema's defaults.
  const defaults = useMemo(
    () =>
      inherited
        ? {
            ...schemaDefaults,
            ...((inherited.config as Record<string, unknown> | null) ?? {}),
          }
        : schemaDefaults,
    [schemaDefaults, inherited],
  );

  // Each item of a keyed array is marked with the key it was read under, so
  // the form tells a saved item from one added (or renamed) since.
  const [storedValues, setStoredValues] = useState(
    () => markSaved(initialStored, jsonSchema) as Record<string, unknown>,
  );
  // The form shows the stored config over the defaults (or the defaults
  // alone after "Defaults"), with the user's edits on top. Derived rather
  // than copied, so defaults that arrive later (inherited values) show up in
  // every field the user has not set.
  const [fromDefaults, setFromDefaults] = useState(false);
  const [edits, setEdits] = useState<ReadonlyMap<string, FieldEdit>>(
    () => new Map(),
  );
  const values = useMemo(() => {
    let result = fromDefaults ? defaults : deepMerge(defaults, storedValues);
    for (const { path, value } of edits.values()) {
      result = setAtPath(result, path, value);
    }
    return result;
  }, [defaults, storedValues, fromDefaults, edits]);

  const [errors, setErrors] = useState<Record<string, FieldProblem>>({});
  // A failed save is told in the form's message, beside the fields it names.
  const saving = useAsyncSubmit({ silent: true });
  const loading = saving.submitting;
  const [message, setMessage] = useState<{
    type: 'success' | 'error';
    text: string;
    /** The fields at fault, by path. A field a plugin's slot
     * component renders shows no inline error, so they are listed here too. */
    fields?: [string, FieldProblem][];
  } | null>(null);

  const isUsingDefaultsOnly = useMemo(
    () => !hasOwnDescendantValue(storedValues, []),
    [storedValues],
  );
  const isExplicitValue = useCallback(
    (path: string[]) => hasOwnValueAtPath(storedValues, path),
    [storedValues],
  );
  const hasExplicitDescendant = useCallback(
    (path: string[]) => hasOwnDescendantValue(storedValues, path),
    [storedValues],
  );

  // Nothing to save until a field changes or the defaults are picked.
  const dirty = edits.size > 0 || fromDefaults;
  useUnsavedEdits(dirty);

  const isDirty = useCallback(
    (path: string[]) => edits.has(path.join('.')),
    [edits],
  );

  const updateValue = useCallback((path: string[], value: unknown) => {
    if (path.length === 0) return;
    const dotPath = path.join('.');
    setEdits((prev) => {
      const next = new Map(prev);
      // Re-inserted last, so a later edit of a parent applies after it.
      next.delete(dotPath);
      next.set(dotPath, { path, value });
      return next;
    });

    setErrors((prev) => {
      if (!prev[dotPath]) return prev;
      const next = { ...prev };
      delete next[dotPath];
      return next;
    });
  }, []);

  /** A refused field as the form names it: its titles and its items. */
  const nameField = useFieldName();
  function fieldName(path: string): string {
    return nameField(
      { pluginId, namespace: schema.namespace, schema: jsonSchema },
      path,
      values,
    );
  }

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault();

    const validationErrors = validateAll(values, jsonSchema);
    if (Object.keys(validationErrors).length > 0) {
      setErrors(validationErrors);
      setMessage({
        type: 'error',
        text: t('plugins.config.fixFields'),
        fields: Object.entries(validationErrors),
      });
      return;
    }

    void saving.submit(() =>
      save().catch((error: unknown) => {
        showRefusal(error);
        throw error;
      }),
    );
  }

  async function save() {
    setMessage(null);

    const dirtyTopKeys = new Set<string>();
    for (const { path } of edits.values()) dirtyTopKeys.add(path[0]);
    if (fromDefaults) {
      for (const key of Object.keys(storedValues)) dirtyTopKeys.add(key);
    }
    const payload: Record<string, unknown> = {};
    for (const key of Object.keys(values)) {
      if (Object.hasOwn(storedValues, key) || dirtyTopKeys.has(key)) {
        payload[key] = values[key];
      }
    }

    const written = forWrite(payload, jsonSchema) as Record<string, unknown>;
    const { error, config: saved } = await putConfig(written);
    if (error) throw error;

    // The server's answer: each secret it stores shows the ref it now holds,
    // which the next save sends back to keep it.
    setStoredValues(
      markSaved(saved ?? {}, jsonSchema) as Record<string, unknown>,
    );
    setFromDefaults(false);
    setEdits(new Map());
    const message = t('plugins.config.saveSuccess');
    if (scope?.scope === 'problem') toastSaved(scope.problemId, message);
    else toast.success(message);
    void announceChange('configs', configIds(scope));
  }

  function showRefusal(error: unknown) {
    const fieldErrors = serverFieldErrors(error);
    const fields = Object.entries(fieldErrors);
    // A secret the write never read the stored value of has none to keep:
    // its field is entered again.
    const forgotten = notStoredSecrets(error);
    if (forgotten.length > 0) {
      setStoredValues(
        (prev) =>
          forgetStoredSecrets(prev, values, forgotten) as Record<
            string,
            unknown
          >,
      );
      setEdits((prev) => {
        const next = new Map(prev);
        for (const path of forgotten) next.delete(path.join('.'));
        return next;
      });
    }
    setErrors(fieldErrors);
    // The fields say what is wrong with them; any other failure says why.
    const failure = t('plugins.config.saveError');
    setMessage({
      type: 'error',
      text: fields.length > 0 ? failure : errorMessage(error, failure),
      fields,
    });
  }

  function handleReset() {
    setFromDefaults(true);
    setEdits(new Map());
    setErrors({});
    setMessage(null);
  }

  // Deleting drops every stored value at this scope at once, so it asks first.
  function handleDelete() {
    confirm({
      title: t('plugins.config.deleteConfirm'),
      description: t('plugins.config.deleteHint'),
      confirmLabel: t('plugins.config.delete'),
      destructive: true,
      failureMessage: t('plugins.config.deleteError'),
      onConfirm: deleteStored,
    });
  }

  async function deleteStored() {
    setMessage(null);
    const { error } = await deleteConfig();
    if (error) throw error;

    setStoredValues({});
    setFromDefaults(false);
    setEdits(new Map());
    setErrors({});
    toast.success(t('plugins.config.deleteSuccess'));
    void announceChange('configs', configIds(scope));
  }

  return (
    <StoredValues value={storedValues}>
      <form onSubmit={handleSubmit} className="grid gap-4">
        {schema.description && (
          <p className="text-sm text-muted-foreground leading-relaxed">
            {pluginId
              ? pluginText(
                  pluginKeys.configDescription(pluginId, schema.namespace),
                  schema.description,
                )
              : schema.description}
          </p>
        )}

        {pluginId && (
          <Slot
            name={`config.form.${pluginId}.${schema.namespace}`}
            as="div"
            slotProps={{
              scope,
              pluginId,
              namespace: schema.namespace,
              values: unmarked(values),
              storedValues: unmarked(storedValues),
              schema: jsonSchema,
              isUsingDefaultsOnly,
              inherited,
              hasExplicitValue: (path: string | string[]) =>
                isExplicitValue(Array.isArray(path) ? path : [path]),
            }}
          />
        )}

        {isUsingDefaultsOnly && (
          <p className="flex items-center gap-2 text-xs text-muted-foreground">
            <Info className="h-3.5 w-3.5 shrink-0" aria-hidden />
            {t('plugins.config.unsetNotice')}
          </p>
        )}

        <div>
          <SchemaFields
            schema={jsonSchema}
            values={values}
            rootValues={values}
            path={[]}
            updateValue={updateValue}
            errors={errors}
            pluginId={pluginId}
            namespace={schema.namespace}
            scope={scope}
            isExplicitValue={isExplicitValue}
            hasExplicitDescendant={hasExplicitDescendant}
            isDirty={isDirty}
            inherited={inherited}
          />
        </div>

        {message && (
          <div
            role={message.type === 'error' ? 'alert' : 'status'}
            className={`rounded-lg px-4 py-3 text-sm ${
              message.type === 'success'
                ? 'bg-green-500/10 text-green-600 dark:text-green-400 border border-green-500/20'
                : 'bg-destructive/10 text-destructive border border-destructive/20'
            }`}
          >
            {message.text}
            {message.fields && message.fields.length > 0 && (
              <ShowMoreList
                items={message.fields}
                buttonClassName="mt-1 h-7 px-2 text-xs"
              >
                {(fields) => (
                  <ul className="mt-1 list-disc pl-5">
                    {fields.map(([path, problem]) => (
                      <li key={path}>
                        {path ? (
                          <span className="font-medium">{fieldName(path)}</span>
                        ) : null}
                        {path ? ': ' : null}
                        {problemText(problem)}
                      </li>
                    ))}
                  </ul>
                )}
              </ShowMoreList>
            )}
          </div>
        )}

        <SheetFooter className="sticky -bottom-5 z-10 -mx-6 mt-2 flex-row items-center gap-2 border-t bg-background/95 px-6 py-3 backdrop-blur sm:gap-2">
          <div className="mr-auto flex gap-2">
            <WithTooltip content={t('plugins.config.defaultsHint')}>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={handleReset}
                disabled={loading}
              >
                <RotateCcw className="mr-1.5 h-3.5 w-3.5" />
                {t('plugins.config.defaults')}
              </Button>
            </WithTooltip>
            <WithTooltip content={t('plugins.config.deleteHint')}>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={handleDelete}
                disabled={loading || isUsingDefaultsOnly}
                className="text-destructive hover:bg-destructive/10 hover:text-destructive"
              >
                <Trash2 className="mr-1.5 h-3.5 w-3.5" />
                {t('plugins.config.delete')}
              </Button>
            </WithTooltip>
          </div>
          {dirty && (
            <span className="hidden text-xs text-muted-foreground sm:inline">
              {t('plugins.config.unsaved')}
            </span>
          )}
          <Button type="submit" size="sm" disabled={loading}>
            {loading ? t('plugins.config.saving') : t('plugins.config.save')}
          </Button>
        </SheetFooter>
      </form>
      {confirmDialog}
    </StoredValues>
  );
}
