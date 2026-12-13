import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  PaginatedList,
  QueryView,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from '../api';
import { personName } from '../lib/format';
import { similarityPath, submissionPath } from '../lib/links';
import type { Passage } from '../types';

export function AnalysisDialog({
  contestId,
  passage,
  onClose,
}: {
  contestId: number;
  passage: Passage;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const query = useQuery({
    queryKey: [...keys.all(contestId), 'common-lines', passage.id],
    queryFn: () => api.commonLines(passage.id),
  });
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <DialogContent className="flex h-[92vh] w-[96vw] max-w-[1400px] flex-col gap-3 p-5 max-sm:p-3 sm:max-w-[1400px]">
        <DialogHeader className="min-w-0 pr-6 text-left">
          <DialogTitle className="truncate">
            {t('dolos.analysis.example', { label: passage.label })}
          </DialogTitle>
          <DialogDescription>
            {t('dolos.analysis.commonHint')}
          </DialogDescription>
        </DialogHeader>
        <QueryView query={query} failure={t('dolos.page.loadFailed')}>
          {(lines) => (
            <>
              <Link
                className="text-sm text-primary hover:underline"
                to={submissionPath(contestId, passage.submission_id)}
              >
                {t('dolos.analysis.version', { id: passage.submission_id })}
              </Link>
              <SharedBy contestId={contestId} passage={passage} />
              <pre className="min-h-0 overflow-auto rounded-md border bg-muted/30 p-3 text-xs leading-5">
                {lines
                  .map(
                    (line, i) =>
                      String(passage.first_line + i).padStart(4) + '   ' + line,
                  )
                  .join('\n')}
              </pre>
            </>
          )}
        </QueryView>
      </DialogContent>
    </Dialog>
  );
}

function SharedBy({
  contestId,
  passage,
}: {
  contestId: number;
  passage: Passage;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const [page, setPage] = useState(1);
  const query = useQuery({
    queryKey: [...keys.all(contestId), 'shared-by', passage.id, page],
    queryFn: () => api.sharedBy(passage.id, page),
  });
  return (
    <QueryView query={query} failure={t('dolos.page.loadFailed')}>
      {(data) => (
        <PaginatedList
          items={data.data}
          pagination={data.pagination}
          onPageChange={setPage}
          loading={query.isFetching}
        >
          {(users) => (
            <div className="flex max-h-28 flex-wrap gap-x-3 gap-y-1 overflow-auto text-sm">
              {users.map((user) => (
                <Link
                  key={user.user_id}
                  className="text-primary hover:underline"
                  to={similarityPath(contestId, {
                    tab: 'history',
                    userId: user.user_id,
                    problemId: passage.problem_id,
                  })}
                >
                  {personName(user.username, user.display_name)}
                </Link>
              ))}
            </div>
          )}
        </PaginatedList>
      )}
    </QueryView>
  );
}
