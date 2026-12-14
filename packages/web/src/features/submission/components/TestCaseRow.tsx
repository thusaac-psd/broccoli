import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  getVerdictLabel,
  type ShownStatus,
  TestCaseOutput,
  type TestCaseResult,
  verdictStyle,
} from '@broccoli/web-sdk/submission';
import { Button } from '@broccoli/web-sdk/ui';
import { cn, formatKibibytes } from '@broccoli/web-sdk/utils';
import { ChevronDown } from 'lucide-react';
import { type ReactNode, useState } from 'react';

/** The outputs a test case's details show, in order. */
const DETAIL_FIELDS = [
  'checker_output',
  'input',
  'expected_output',
  'stdout',
  'stderr',
] as const;

export function TestCaseRow({
  testCase,
  index,
  submissionId,
  judgementId,
  status,
  note,
}: {
  testCase: TestCaseResult;
  index: number;
  submissionId: number;
  judgementId?: number | null;
  status: ShownStatus;
  /** A badge after the verdict, such as how it changed between versions. */
  note?: ReactNode;
}) {
  const { t } = useTranslation();
  const [detailsOpen, setDetailsOpen] = useState(false);
  const hasDetails = !!(
    testCase.checker_output ||
    testCase.input ||
    testCase.expected_output ||
    testCase.stdout ||
    testCase.stderr
  );
  const style = verdictStyle(testCase.verdict, status);
  const Icon = style.icon;

  const toggle = () => setDetailsOpen((open) => !open);

  return (
    <div className={style.surface}>
      {/* The whole row toggles the details for a pointer; the chevron is the
          control for keyboards and screen readers. */}
      <div
        className={cn(
          'flex min-h-9 items-center gap-2 px-3 py-1 text-sm',
          hasDetails && 'cursor-pointer',
        )}
        onClick={hasDetails ? toggle : undefined}
      >
        <Icon className={cn('h-4 w-4 shrink-0', style.text)} aria-hidden />
        <span className="shrink-0 font-medium tabular-nums">
          {t('result.testCase', { id: String(index) })}
        </span>
        {/* The verdict in words: TLE and pending share an icon and differ
            only by colour. */}
        <span className="flex min-w-0 flex-1 items-center gap-2">
          <span className={cn('truncate', style.text)}>
            {testCase.verdict && getVerdictLabel(testCase.verdict, t)}
          </span>
          {note}
        </span>
        <span className="shrink-0 text-right text-xs tabular-nums text-muted-foreground empty:hidden sm:w-16 sm:empty:block">
          {testCase.time_used != null &&
            t('result.timeValue', { value: String(testCase.time_used) })}
        </span>
        <span className="shrink-0 text-right text-xs tabular-nums text-muted-foreground empty:hidden sm:w-20 sm:empty:block">
          {testCase.memory_used != null &&
            formatKibibytes(testCase.memory_used)}
        </span>
        <span className="flex w-7 shrink-0 justify-end">
          {hasDetails && (
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="h-7 w-7"
              aria-label={t(
                detailsOpen ? 'result.hideDetails' : 'result.showDetails',
              )}
              aria-expanded={detailsOpen}
              onClick={(event) => {
                event.stopPropagation();
                toggle();
              }}
            >
              <ChevronDown
                className={cn(
                  'h-4 w-4 transition-transform',
                  detailsOpen && 'rotate-180',
                )}
              />
            </Button>
          )}
        </span>
      </div>
      {hasDetails && detailsOpen && (
        <div className="space-y-2 px-3 pb-3">
          {DETAIL_FIELDS.map((field) => (
            <TestCaseOutput
              key={field}
              submissionId={submissionId}
              judgementId={judgementId}
              testCase={testCase}
              field={field}
              label={t(
                (
                  {
                    checker_output: 'result.checkerOutput',
                    input: 'result.input',
                    expected_output: 'result.expectedOutput',
                    stdout: 'result.stdout',
                    stderr: 'result.stderr',
                  } as const
                )[field],
              )}
            />
          ))}
        </div>
      )}
    </div>
  );
}
