import { useApiClient } from '@/api';
import { storedTextOf } from '@/problem/stored-text';
import { StoredTextState } from '@/problem/stored-text-state';
import { fetchTestCasePage } from '@/submission/fetch-test-case-page';
import type { TestCaseResult } from '@/submission/types';
import { TextPreview } from '@/ui/text-preview';

export function TestCaseOutput({
  submissionId,
  judgementId,
  testCase,
  field,
  label,
}: {
  submissionId: number;
  judgementId?: number | null;
  testCase: TestCaseResult;
  field: 'input' | 'expected_output' | 'stdout' | 'stderr' | 'checker_output';
  label: string;
}) {
  const api = useApiClient();
  const value = testCase[field];
  if (!value) return null;
  if (typeof value !== 'string' && value.state !== 'text') {
    return (
      <div className="space-y-1">
        <p className="text-sm font-medium">{label}</p>
        <StoredTextState body={value} />
      </div>
    );
  }
  const text = typeof value === 'string' ? value : value.text;
  if (!text) return null;
  return (
    <TextPreview
      key={`${testCase.id}:${field}`}
      label={label}
      text={text}
      loadText={async (signal) => {
        const page = await fetchTestCasePage(
          api,
          submissionId,
          judgementId,
          { result_id: testCase.id, full_output: true },
          signal,
        );
        const result = page.test_case_results.find(
          (tc) => tc.id === testCase.id,
        );
        const full = result?.[field];
        const fullText = typeof full === 'string' ? full : storedTextOf(full);
        if (fullText === undefined)
          throw new Error('Testcase output is no longer available');
        return fullText;
      }}
    />
  );
}
