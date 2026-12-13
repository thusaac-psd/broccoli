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
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery } from '@tanstack/react-query';
import { useMemo, useState } from 'react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from '../api';
import { lineChanges } from '../lib/changes';
import { percent, personName, sourceLines } from '../lib/format';
import { similarityPath, submissionPath } from '../lib/links';
import type { HistoryDetail, Passage } from '../types';

export type Inspection =
  | { kind: 'history'; id: number; previous?: number; title: string }
  | { kind: 'common'; passage: Passage; title: string };

export function AnalysisDialog({
  contestId,
  inspection,
  onClose,
}: {
  contestId: number;
  inspection: Inspection;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const query = useQuery({
    queryKey: [...keys.all(contestId), 'inspection', inspection],
    queryFn: async () => {
      switch (inspection.kind) {
        case 'history':
          return {
            kind: inspection.kind,
            detail: await api.versions(inspection.id, inspection.previous),
          };
        case 'common':
          return {
            kind: inspection.kind,
            detail: await api.versions(inspection.passage.submission_id),
            passage: inspection.passage,
          };
      }
    },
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
          <DialogTitle className="truncate">{inspection.title}</DialogTitle>
          <DialogDescription>
            {t(
              inspection.kind === 'common'
                ? 'dolos.analysis.commonHint'
                : 'dolos.analysis.historyDescription',
            )}
          </DialogDescription>
        </DialogHeader>
        <QueryView query={query} failure={t('dolos.page.loadFailed')}>
          {(data) => {
            const { left, right } = data.detail;
            if (data.kind === 'common' || left.id === right.id) {
              const start =
                data.kind === 'common' ? data.passage.first_line : 1;
              const end =
                data.kind === 'common' ? data.passage.last_line : undefined;
              return (
                <>
                  <Link
                    className="text-sm text-primary hover:underline"
                    to={submissionPath(contestId, right.id)}
                  >
                    {t('dolos.analysis.version', { id: right.id })}
                  </Link>
                  {data.kind === 'common' && (
                    <SharedBy contestId={contestId} passage={data.passage} />
                  )}
                  <pre className="min-h-0 overflow-auto rounded-md border bg-muted/30 p-3 text-xs leading-5">
                    {sourceLines(right.source)
                      .slice(start - 1, end)
                      .map(
                        (line, i) =>
                          String(start + i).padStart(4) + '   ' + line,
                      )
                      .join('\n')}
                  </pre>
                </>
              );
            }
            return <Changes contestId={contestId} detail={data.detail} />;
          }}
        </QueryView>
      </DialogContent>
    </Dialog>
  );
}

function Changes({
  contestId,
  detail,
}: {
  contestId: number;
  detail: HistoryDetail;
}) {
  const { t } = useTranslation();
  const { left, right, coverage } = detail;
  const before = useMemo(() => sourceLines(left.source), [left.source]);
  const after = useMemo(() => sourceLines(right.source), [right.source]);
  const rows = useMemo(
    () => lineChanges(left.source, right.source),
    [left.source, right.source],
  );
  const equal = rows.filter(
    ([x, y]) => x !== null && y !== null && before[x - 1] === after[y - 1],
  ).length;
  return (
    <>
      <div className="flex flex-wrap items-center gap-x-5 gap-y-1 text-sm tabular-nums">
        <span className="text-emerald-700 dark:text-emerald-400">
          {t('dolos.analysis.added', { count: after.length - equal })}
        </span>
        <span className="text-red-700 dark:text-red-400">
          {t('dolos.analysis.removed', { count: before.length - equal })}
        </span>
        {coverage && (
          <span>
            {t('dolos.analysis.retained', {
              old: percent(coverage.left),
              added: 100 - percent(coverage.right),
            })}
          </span>
        )}
      </div>
      <div className="min-h-0 overflow-auto">
        <PaginatedList items={rows} pageSize={500}>
          {(items) => (
            <table className="w-full table-fixed border-collapse font-mono text-xs leading-5">
              <thead className="sticky top-0 bg-muted text-left font-sans">
                <tr>
                  {[left, right].map((v) => (
                    <th key={v.id} className="w-1/2 border px-2 py-1">
                      <Link
                        to={submissionPath(contestId, v.id)}
                        className="text-primary hover:underline"
                      >
                        {t('dolos.analysis.version', { id: v.id })}
                      </Link>{' '}
                      · {v.language}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {items.map(([x, y]) => {
                  const old = x === null ? null : before[x - 1],
                    fresh = y === null ? null : after[y - 1];
                  const changed = old !== fresh;
                  return (
                    <tr key={String(x) + '/' + String(y)}>
                      <td
                        className={cn(
                          'border-x align-top',
                          changed && x !== null && 'bg-red-500/15',
                        )}
                      >
                        <Line number={x} text={old} />
                      </td>
                      <td
                        className={cn(
                          'border-x align-top',
                          changed && y !== null && 'bg-emerald-500/15',
                        )}
                      >
                        <Line number={y} text={fresh} />
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
        </PaginatedList>
      </div>
    </>
  );
}

function Line({
  number,
  text,
}: {
  number: number | null;
  text: string | null;
}) {
  return (
    <div className="flex gap-2 px-1">
      <span className="w-8 shrink-0 select-none text-right text-muted-foreground">
        {number}
      </span>
      <span className="min-w-0 whitespace-pre-wrap break-all">{text}</span>
    </div>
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
