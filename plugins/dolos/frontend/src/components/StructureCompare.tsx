import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  QueryView,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ArrowLeftRight, Bot } from 'lucide-react';

import { keys, useSimilarityApi } from '../api';
import { percent, personName } from '../lib/format';
import { submissionPath } from '../lib/links';
import type { Likeness } from '../types';
import { ComparePanes, ProblemLabel } from './CompareDialog';

/** A submission beside the AI reference its structure is most like. */
export function StructureCompareDialog({
  contestId,
  submissionId,
  onClose,
}: {
  contestId: number;
  submissionId: number | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const query = useQuery({
    queryKey: keys.likeness(contestId, submissionId ?? 0),
    queryFn: () => api.likeness(submissionId ?? 0),
    enabled: submissionId != null,
  });

  return (
    <Dialog open={submissionId != null} onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="flex h-[92vh] w-[96vw] max-w-[1400px] flex-col gap-3 p-5 max-sm:p-4 sm:max-w-[1400px]">
        <QueryView
          query={query}
          failure={t('dolos.habits.structureLoadFailed')}
          notFound={t('dolos.habits.structureNotFound')}
        >
          {(detail) => (
            <Body
              key={detail.submission_id}
              contestId={contestId}
              detail={detail}
            />
          )}
        </QueryView>
        {query.data === undefined && (
          <DialogHeader className="sr-only">
            <DialogTitle>{t('dolos.compare.title')}</DialogTitle>
            <DialogDescription>
              {t('dolos.habits.structureDescription')}
            </DialogDescription>
          </DialogHeader>
        )}
      </DialogContent>
    </Dialog>
  );
}

function Body({ contestId, detail }: { contestId: number; detail: Likeness }) {
  const { t } = useTranslation();
  const name = personName(detail.username, detail.display_name);
  const reference = detail.reference_label || t('dolos.references.unlabelled');
  return (
    <>
      <DialogHeader className="space-y-1 text-left">
        <div className="flex flex-wrap items-center gap-2 pr-8">
          <ProblemLabel label={detail.label ?? '?'} />
          <DialogTitle className="flex flex-wrap items-center gap-2 text-base">
            <span>{name}</span>
            <ArrowLeftRight className="h-4 w-4 text-muted-foreground" />
            <span className="inline-flex items-center gap-1.5">
              <Bot className="h-4 w-4 text-muted-foreground" />
              {reference}
            </span>
          </DialogTitle>
        </div>
        <DialogDescription asChild>
          <div className="flex flex-wrap items-center gap-x-5 gap-y-1 text-sm text-muted-foreground">
            <span>{detail.title}</span>
            <span>
              {t('dolos.habits.structureAlike', {
                share: percent(detail.alike),
              })}
            </span>
            <span>
              {t('dolos.habits.structureScore', {
                score: detail.score.toFixed(1),
              })}
            </span>
          </div>
        </DialogDescription>
      </DialogHeader>
      <p className="text-xs text-muted-foreground">
        {t('dolos.habits.structureDescription')}
      </p>
      <ComparePanes
        fragments={detail.fragments}
        left={{
          title: name,
          language: detail.left.language,
          href: submissionPath(contestId, detail.submission_id),
          source: detail.left.source,
        }}
        right={{
          title: reference,
          language: detail.right.language,
          source: detail.right.source,
        }}
      />
    </>
  );
}
