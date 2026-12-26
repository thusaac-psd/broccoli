import { useApiBasePath } from '@broccoli/web-sdk/api';
import type { StoredText } from '@broccoli/web-sdk/problem';
import { Skeleton } from '@broccoli/web-sdk/ui';
import { useCallback } from 'react';

import { Markdown } from '@/components/Markdown';

import { scopeAttachmentUrl } from '../api/problem-scope';
import type { SampleContentMap } from '../utils/sample-contents';
import { ProblemSamplesSection } from './ProblemSamplesSection';

type CopySampleHandler = (
  tcId: number,
  sampleIndex: number,
  type: 'input' | 'output',
  anchorEl: HTMLElement,
  inlineContent?: StoredText,
) => Promise<void>;

type DownloadSampleHandler = (
  tcId: number,
  sampleIndex: number,
  type: 'input' | 'output',
) => Promise<void>;

interface ProblemSample {
  id: number;
  input_size: number;
  output_size: number;
  description?: string | null;
}

interface ProblemData {
  id: number;
  content: string;
  updated_at: string;
  samples: ProblemSample[];
}

interface ProblemDescriptionTabProps {
  problem: ProblemData | undefined;
  /** The contest the problem is read through, if any. */
  contestId?: number;
  isLoading: boolean;
  sampleContents: SampleContentMap;
  copiedKey: string | null;
  onCopySample: CopySampleHandler;
  onDownloadSample: DownloadSampleHandler;
}

export function ProblemDescriptionTab({
  problem,
  contestId,
  isLoading,
  sampleContents,
  copiedKey,
  onCopySample,
  onDownloadSample,
}: ProblemDescriptionTabProps) {
  const apiBasePath = useApiBasePath();
  const problemId = problem?.id;
  const resolveUrl = useCallback(
    (url: string | undefined) =>
      problemId === undefined
        ? url
        : scopeAttachmentUrl(apiBasePath, url, problemId, contestId),
    [apiBasePath, problemId, contestId],
  );

  if (isLoading) {
    return (
      <div className="space-y-3">
        <Skeleton className="h-5 w-64" />
        <Skeleton className="h-5 w-48" />
        <Skeleton className="h-24 w-full" />
      </div>
    );
  }

  if (!problem) return null;

  return (
    <div className="prose prose-sm dark:prose-invert max-w-none">
      <Markdown resolveUrl={resolveUrl} revision={problem.updated_at}>
        {problem.content}
      </Markdown>

      <ProblemSamplesSection
        samples={problem.samples}
        resolveUrl={resolveUrl}
        revision={problem.updated_at}
        sampleContents={sampleContents}
        copiedKey={copiedKey}
        onCopySample={onCopySample}
        onDownloadSample={onDownloadSample}
      />
    </div>
  );
}
