import {
  API_LIMITS,
  errorCodeText,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { getVerdictLabel } from '@broccoli/web-sdk/submission';
import { WithTooltip } from '@broccoli/web-sdk/ui';
import { cn, formatKibibytes } from '@broccoli/web-sdk/utils';
import { ChevronDown, ChevronRight, Plus, Terminal } from 'lucide-react';
import type { ReactNode } from 'react';

import type { SubmissionEntry } from '@/features/submission/hooks/use-submissions';

import { ClosableTab } from './ClosableTab';
import {
  addCase,
  type CustomCase,
  type CustomRun,
  editCase,
  removeCase,
  type RunView,
  runView,
  verdictTells,
} from './custom-run';

interface CustomRunPanelProps {
  run: CustomRun;
  onChange: (change: (run: CustomRun) => CustomRun) => void;
  latest: SubmissionEntry | null;
}

/** The custom test cases under the editor, and what the latest run did. */
export function CustomRunPanel({ run, onChange, latest }: CustomRunPanelProps) {
  const { t } = useTranslation();
  const active = run.cases.find((tc) => tc.id === run.activeId) ?? run.cases[0];

  return (
    <div className="flex flex-col gap-1.5">
      <button
        type="button"
        onClick={() => onChange((prev) => ({ ...prev, open: !prev.open }))}
        className="flex items-center gap-1.5 px-1 py-1 text-xs font-medium text-muted-foreground hover:text-foreground transition-colors self-start"
      >
        {run.open ? (
          <ChevronDown className="h-3 w-3" />
        ) : (
          <ChevronRight className="h-3 w-3" />
        )}
        <Terminal className="h-3 w-3" />
        {t('editor.customInput')}
      </button>
      {run.open && (
        <div className="flex flex-col gap-2">
          <div
            className="flex items-center gap-0 text-xs overflow-x-auto"
            style={{ scrollbarWidth: 'none' }}
          >
            {run.cases.map((tc, i) => (
              <ClosableTab
                key={tc.id}
                label={t('editor.caseLabel', { index: i + 1 })}
                active={tc.id === active.id}
                onSelect={() =>
                  onChange((prev) => ({ ...prev, activeId: tc.id }))
                }
                onClose={
                  run.cases.length > 1
                    ? () => onChange((prev) => removeCase(prev, tc.id))
                    : undefined
                }
                closeLabel={t('editor.removeTestCase', { index: i + 1 })}
                className="py-1"
              />
            ))}
            {run.cases.length < API_LIMITS.customTestCasesMax && (
              <WithTooltip content={t('editor.addTestCase')}>
                <button
                  aria-label={t('editor.addTestCase')}
                  type="button"
                  onClick={() => onChange(addCase)}
                  className="px-1.5 py-1 text-muted-foreground hover:text-foreground transition-colors"
                >
                  <Plus className="h-3.5 w-3.5" />
                </button>
              </WithTooltip>
            )}
          </div>

          <CaseFields
            tc={active}
            onEdit={(change) =>
              onChange((prev) => editCase(prev, active.id, change))
            }
          />
          <RunOutcome view={runView(run, latest)} latest={latest} />
        </div>
      )}
    </div>
  );
}

const FIELD =
  'w-full resize-y rounded-md border bg-muted/50 px-3 py-2 font-mono text-sm leading-relaxed placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-ring min-h-[4.5rem] max-h-[12rem]';

function CaseFields({
  tc,
  onEdit,
}: {
  tc: CustomCase;
  onEdit: (change: Partial<CustomCase>) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="grid grid-cols-2 gap-2">
      <div className="flex flex-col gap-1">
        <label className="text-xs font-medium text-muted-foreground">
          {t('editor.stdin')}
        </label>
        <textarea
          aria-label={t('editor.stdin')}
          value={tc.input}
          onChange={(e) => onEdit({ input: e.target.value })}
          placeholder={t('editor.inputPlaceholder')}
          spellCheck={false}
          className={FIELD}
        />
      </div>
      <div className="flex flex-col gap-1">
        <label className="text-xs font-medium text-muted-foreground">
          {t('editor.expectedOutput')}
          <span className="ml-1 text-muted-foreground font-normal">
            ({t('editor.optional')})
          </span>
        </label>
        <textarea
          aria-label={t('editor.expectedOutput')}
          value={tc.expectedOutput}
          onChange={(e) => onEdit({ expectedOutput: e.target.value })}
          placeholder={t('editor.expectedOutputPlaceholder')}
          spellCheck={false}
          className={FIELD}
        />
      </div>
    </div>
  );
}

function RunOutcome({
  view,
  latest,
}: {
  view: RunView | null;
  latest: SubmissionEntry | null;
}) {
  const { t, lookup } = useTranslation();
  const errorMessage = useErrorMessage();
  if (!view) return null;
  const result = latest?.codeRun?.result;
  const compileOutput = result?.compile_output;
  // Why the run failed, when the server names a cause for the viewer. Cases
  // that finished before the failure show under it.
  const cause =
    latest?.status === 'done' && result?.error_code
      ? errorCodeText(result.error_code, { lookup })
      : undefined;
  return (
    <>
      {view.running && (
        <div
          role="status"
          className="rounded-md border bg-muted/30 px-3 py-2 text-sm text-muted-foreground animate-pulse"
        >
          {view.running.total > 1
            ? t('editor.runningCases', view.running)
            : t('editor.running')}
        </div>
      )}
      {(view.failure === 'refused' ||
        view.failure === 'systemError' ||
        cause) && (
        <div
          role="alert"
          className="rounded-md border border-destructive/30 bg-destructive/5 px-3 py-2 text-sm text-destructive"
        >
          {view.failure === 'refused'
            ? errorMessage(latest?.error, t('toast.submission.runError'))
            : (cause ?? t('editor.runSystemError'))}
        </div>
      )}
      {view.failure === 'compilationError' && (
        <div className="rounded-md border bg-muted/30 overflow-hidden">
          <div className="px-3 py-1.5 border-b bg-muted/50 text-xs font-medium text-amber-600 dark:text-amber-400">
            {t('editor.compilationError')}
          </div>
          {compileOutput && (
            <pre className="px-3 py-2 font-mono text-xs whitespace-pre-wrap text-foreground/80 max-h-[8rem] overflow-y-auto">
              {compileOutput}
            </pre>
          )}
        </div>
      )}
      {view.result && (
        <CaseResult
          result={view.result}
          outdated={view.outdated}
          compileOutput={compileOutput}
        />
      )}
    </>
  );
}

function CaseResult({
  result,
  outdated,
  compileOutput,
}: {
  result: NonNullable<RunView['result']>;
  outdated: boolean;
  compileOutput: string | null | undefined;
}) {
  const { t } = useTranslation();
  const tells = verdictTells(result.verdict, result.expected_output != null);
  return (
    <div
      className={cn(
        'rounded-md border bg-muted/30 overflow-hidden',
        outdated && 'opacity-60',
      )}
    >
      <div className="flex flex-wrap items-center gap-x-3 px-3 py-1.5 bg-muted/50 text-xs">
        <span
          className={cn(
            'font-medium',
            !tells
              ? 'text-foreground'
              : result.verdict === 'Accepted'
                ? 'text-green-600 dark:text-green-400'
                : 'text-red-600 dark:text-red-400',
          )}
        >
          {tells ? getVerdictLabel(result.verdict, t) : t('editor.executed')}
        </span>
        {result.time_used != null && (
          <span className="text-muted-foreground">
            {t('result.timeValue', { value: result.time_used })}
          </span>
        )}
        {result.memory_used != null && (
          <span className="text-muted-foreground">
            {formatKibibytes(result.memory_used)}
          </span>
        )}
        {outdated && (
          <span className="ml-auto text-muted-foreground">
            {t('editor.runOutdated')}
          </span>
        )}
      </div>
      {compileOutput && (
        <OutputBlock label={t('editor.compilerOutput')} small>
          {compileOutput}
        </OutputBlock>
      )}
      {result.stdout != null && (
        <OutputBlock label={t('editor.stdout')}>
          {result.stdout || t('editor.emptyOutput')}
        </OutputBlock>
      )}
      {result.stderr && (
        <OutputBlock label={t('editor.stderr')} small>
          {result.stderr}
        </OutputBlock>
      )}
      {!compileOutput && result.stdout == null && !result.stderr && (
        <div className="px-3 py-2 border-t text-sm text-muted-foreground">
          {t('editor.noOutput')}
        </div>
      )}
    </div>
  );
}

function OutputBlock({
  label,
  small = false,
  children,
}: {
  label: string;
  small?: boolean;
  children: ReactNode;
}) {
  return (
    <div className="px-3 py-2 border-t">
      <div className="text-xs font-medium text-muted-foreground mb-1">
        {label}
      </div>
      <pre
        className={cn(
          'font-mono whitespace-pre-wrap overflow-y-auto',
          small
            ? 'text-xs text-foreground/80 max-h-[8rem]'
            : 'text-sm text-foreground max-h-[10rem]',
        )}
      >
        {children}
      </pre>
    </div>
  );
}
