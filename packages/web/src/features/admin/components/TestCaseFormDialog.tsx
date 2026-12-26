import { API_LIMITS, useApiClient } from '@broccoli/web-sdk/api';
import {
  isAlreadyDone,
  SubmitEnded,
  useAsyncDialog,
  useIdempotentRequest,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  type StoredText,
  storedTextOf,
  type TestCase,
} from '@broccoli/web-sdk/problem';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
  NumberInput,
  Separator,
  Textarea,
} from '@broccoli/web-sdk/ui';
import { Upload } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { toast } from 'sonner';

import { textOf } from '@/components/config/text-files';
import { RecordLoader } from '@/components/RecordLoader';
import { useUnsavedGuard } from '@/components/UnsavedChanges';
import { SwitchField } from '@/features/admin/components/SwitchField';
import { useTestDataWrite } from '@/features/admin/hooks/use-test-data-write';
import { useSavedJudgingToast } from '@/features/submission/hooks/use-saved-judging-toast';
import { changedFields } from '@/lib/changed-fields';
import { toastUnsettled } from '@/lib/idempotency-feedback';

interface TestCaseFormDialogProps {
  problemId: number;
  testCaseId?: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

interface TestCaseFormValues {
  label: string;
  input: string;
  expectedOutput: string;
  score: number;
  isSample: boolean;
  description: string;
}

/** A test case body as the server keeps it, with its size in bytes. */
interface StoredBody {
  body: StoredText;
  size: number;
}

const NEW_TEST_CASE: TestCaseFormValues = {
  label: '',
  input: '',
  expectedOutput: '',
  score: 0,
  isSample: false,
  description: '',
};

function testCaseFormValues(testCase: TestCase): TestCaseFormValues {
  return {
    label: testCase.label ?? '',
    input: storedTextOf(testCase.input) ?? '',
    expectedOutput: storedTextOf(testCase.expected_output) ?? '',
    score: testCase.score,
    isSample: testCase.is_sample,
    description: testCase.description ?? '',
  };
}

function testCaseFields(values: TestCaseFormValues) {
  return {
    input: values.input,
    expected_output: values.expectedOutput,
    score: values.score,
    is_sample: values.isSample,
    description: values.description || null,
  };
}

function testCaseUpdateBody(values: TestCaseFormValues) {
  return { ...testCaseFields(values), label: values.label.trim() };
}

export function TestCaseFormDialog({
  problemId,
  testCaseId,
  open,
  onOpenChange,
}: TestCaseFormDialogProps) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const dialog = useAsyncDialog({ open, onOpenChange });
  const isEdit = testCaseId !== undefined;
  const { setUnsaved, leave, prompt } = useUnsavedGuard();

  return (
    <Dialog
      open={dialog.open}
      onOpenChange={(next) =>
        next || dialog.submitting
          ? dialog.onOpenChange(next)
          : leave(() => dialog.onOpenChange(false))
      }
    >
      <DialogContent className="max-w-2xl max-h-[90vh] overflow-y-auto">
        {prompt}
        <DialogHeader>
          <DialogTitle>
            {isEdit ? t('admin.testCases.edit') : t('admin.testCases.create')}
          </DialogTitle>
          <DialogDescription>
            {isEdit ? '' : t('admin.testCases.createDesc')}
          </DialogDescription>
        </DialogHeader>

        {isEdit ? (
          <RecordLoader
            key={testCaseId}
            queryKey={['test-case-edit', problemId, testCaseId]}
            queryFn={async () => {
              const { data, error } = await apiClient.GET(
                '/problems/{id}/test-cases/{tc_id}',
                { params: { path: { id: problemId, tc_id: testCaseId } } },
              );
              if (error) throw error;
              return data;
            }}
          >
            {(testCase) => (
              <TestCaseForm
                problemId={problemId}
                testCaseId={testCaseId}
                initial={testCaseFormValues(testCase)}
                stored={{
                  input: { body: testCase.input, size: testCase.input_size },
                  expectedOutput: {
                    body: testCase.expected_output,
                    size: testCase.output_size,
                  },
                }}
                dialog={dialog}
                onUnsavedChange={setUnsaved}
              />
            )}
          </RecordLoader>
        ) : (
          <TestCaseForm
            problemId={problemId}
            initial={NEW_TEST_CASE}
            dialog={dialog}
            onUnsavedChange={setUnsaved}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}

function TestCaseForm({
  problemId,
  testCaseId,
  initial,
  stored,
  dialog,
  onUnsavedChange,
}: {
  problemId: number;
  /** The test case being edited; creates a new one when absent. */
  testCaseId?: number;
  initial: TestCaseFormValues;
  /**
   * Each body as the server keeps it, with its size. A binary one has no
   * text and the form leaves it as it is (it is never sent back); one
   * missing from storage says so and can be replaced.
   */
  stored?: { input: StoredBody; expectedOutput: StoredBody };
  dialog: ReturnType<typeof useAsyncDialog>;
  /** Whether the form holds edits not saved yet; false once it is gone. */
  onUnsavedChange: (unsaved: boolean) => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const sendIdempotent = useIdempotentRequest();
  const toastSaved = useSavedJudgingToast();
  const [sendTestDataWrite, configBreakDialog] = useTestDataWrite();
  const [values, setValues] = useState(initial);
  const isEdit = testCaseId !== undefined;

  const dirty = (Object.keys(values) as (keyof TestCaseFormValues)[]).some(
    (field) => values[field] !== initial[field],
  );
  useEffect(() => {
    onUnsavedChange(dirty);
    return () => onUnsavedChange(false);
  }, [dirty, onUnsavedChange]);

  const set =
    <K extends keyof TestCaseFormValues>(field: K) =>
    (value: TestCaseFormValues[K]) =>
      setValues((prev) => ({ ...prev, [field]: value }));

  async function save() {
    const createBody = {
      ...testCaseFields(values),
      label: values.label.trim(),
    };

    const result = await sendTestDataWrite((force) =>
      isEdit
        ? apiClient.PATCH('/problems/{id}/test-cases/{tc_id}', {
            params: {
              path: { id: problemId, tc_id: testCaseId },
              query: { force },
            },
            body: changedFields(
              testCaseUpdateBody(initial),
              testCaseUpdateBody(values),
            ),
          })
        : sendIdempotent({ problemId, body: createBody, force }, (key) =>
            apiClient.POST('/problems/{id}/test-cases', {
              headers: { 'Idempotency-Key': key },
              params: { path: { id: problemId }, query: { force } },
              body: createBody,
            }),
          ),
    );
    // The user kept the test data as it is: the form stays open as it was.
    if (result === null) throw new SubmitEnded();

    const refetch = () => announceChange('test-cases', { problem: problemId });
    // Unsettled: the form stays open, so if the test case is not in the
    // list it can be sent again as it is.
    if (toastUnsettled(result.error, t, { refetch })) throw new SubmitEnded();
    if (result.error && !isAlreadyDone(result.error)) throw result.error;
    toastSaved(
      problemId,
      isEdit ? t('toast.testCase.updated') : t('toast.testCase.created'),
    );
    refetch();
  }

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    void dialog.submit(
      save,
      isEdit ? t('admin.editError') : t('admin.createError'),
    );
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      {configBreakDialog}
      <fieldset disabled={dialog.submitting} className="space-y-4">
        <TestDataField
          id="tc-input"
          label={t('admin.testCases.field.input')}
          value={values.input}
          onChange={set('input')}
          placeholder={t('admin.testCases.inputPlaceholder')}
          stored={stored?.input ?? null}
        />
        <TestDataField
          id="tc-expected-output"
          label={t('admin.testCases.field.expectedOutput')}
          value={values.expectedOutput}
          onChange={set('expectedOutput')}
          placeholder={t('admin.testCases.outputPlaceholder')}
          stored={stored?.expectedOutput ?? null}
        />

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
          <div className="space-y-2">
            <Label htmlFor="tc-label">{t('admin.testCases.field.label')}</Label>
            <Input
              id="tc-label"
              value={values.label}
              onChange={(e) => set('label')(e.target.value)}
              maxLength={API_LIMITS.testCaseLabelMaxChars}
              required
              // Spaces alone are no label.
              pattern=".*\S.*"
              placeholder={t('admin.testCases.labelPlaceholder')}
              className="font-mono"
            />
          </div>
          <div className="space-y-2">
            <Label htmlFor="tc-score">{t('admin.testCases.field.score')}</Label>
            <NumberInput
              id="tc-score"
              min={0}
              max={API_LIMITS.testCaseScoreMax}
              value={values.score}
              onChange={(v) => set('score')(v ?? 0)}
              aria-describedby={isEdit ? undefined : 'tc-score-hint'}
            />
            {!isEdit && (
              <p id="tc-score-hint" className="text-xs text-muted-foreground">
                {t('admin.testCases.scoreHint')}
              </p>
            )}
          </div>
          <div className="space-y-2">
            <Label htmlFor="tc-description">
              {t('admin.testCases.field.description')}
            </Label>
            <Textarea
              id="tc-description"
              value={values.description}
              onChange={(e) => set('description')(e.target.value)}
              maxLength={API_LIMITS.testCaseDescriptionMaxChars}
              rows={3}
              placeholder={t('admin.testCases.descriptionPlaceholder')}
            />
          </div>
        </div>

        <Separator />

        <div className="space-y-3">
          <Label className="text-sm text-muted-foreground">
            {t('admin.field.options')}
          </Label>
          <SwitchField
            id="tc-is-sample"
            label={t('admin.testCases.field.isSample')}
            checked={values.isSample}
            onCheckedChange={set('isSample')}
          />
        </div>
      </fieldset>

      <DialogFooter>
        <Button type="submit" disabled={dialog.submitting}>
          {dialog.submitting
            ? t('admin.saving')
            : isEdit
              ? t('admin.save')
              : t('admin.testCases.create')}
        </Button>
      </DialogFooter>
    </form>
  );
}

/** Uploaded text longer than this is not shown in the textarea. */
const MAX_SHOWN_UPLOAD_LENGTH = 100;

/**
 * A test data textarea that can also be filled from a file. A long uploaded
 * file is kept out of the textarea; clicking its summary clears it.
 */
function TestDataField({
  id,
  label,
  value,
  onChange,
  placeholder,
  stored,
}: {
  id: string;
  label: string;
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  /** The body as the server keeps it, when editing one. */
  stored: StoredBody | null;
}) {
  const { t } = useTranslation();
  const fileRef = useRef<HTMLInputElement>(null);
  const [uploaded, setUploaded] = useState(false);

  if (stored?.body.state === 'binary') {
    return (
      <div className="space-y-2">
        <p className="text-sm font-medium">{label}</p>
        <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
          {t('admin.testCases.binaryBody', { size: stored.size })}
        </p>
      </div>
    );
  }
  const missing = stored?.body.state === 'missing_from_storage';

  const handleFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const inputEl = e.currentTarget;
    const file = inputEl.files?.[0];
    if (!file) return;
    try {
      // Text only: the form sends the test data as text, which would change
      // the bytes of anything else. A ZIP upload keeps them.
      const content = textOf(new Uint8Array(await file.arrayBuffer()));
      if (content === null) {
        toast.error(t('admin.testCases.fileNotText', { name: file.name }));
        return;
      }
      onChange(content);
      setUploaded(true);
    } catch {
      toast.error(t('admin.testCases.fileReadError'));
    } finally {
      inputEl.value = '';
    }
  };

  return (
    <div className="space-y-2">
      <Label htmlFor={id}>{label}</Label>
      {missing && (
        <p className="rounded-md border border-destructive/40 px-3 py-2 text-sm text-destructive">
          {t('admin.testCases.missingBody')}
        </p>
      )}
      <input
        ref={fileRef}
        type="file"
        className="hidden"
        onChange={handleFile}
      />
      <Button
        type="button"
        variant="outline"
        onClick={() => fileRef.current?.click()}
        className="w-full"
      >
        <Upload className="h-4 w-4 mr-2" />
        {t('admin.testCases.uploadFile')}
      </Button>
      {uploaded && value.length > MAX_SHOWN_UPLOAD_LENGTH ? (
        <Button
          type="button"
          variant="outline"
          className="w-full"
          onClick={() => {
            onChange('');
            setUploaded(false);
          }}
        >
          {t('admin.testCases.uploadedHidden', { length: value.length })}
        </Button>
      ) : (
        <Textarea
          id={id}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          rows={6}
          className="font-mono text-sm"
          placeholder={placeholder}
        />
      )}
    </div>
  );
}
