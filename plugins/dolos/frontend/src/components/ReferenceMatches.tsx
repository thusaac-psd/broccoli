import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Checkbox,
  DataTable,
  type DataTableColumn,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  FilterDropdown,
  QueryView,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  ArrowLeftRight,
  Bot,
  CheckCircle2,
  CircleDashed,
  Columns2,
  Filter,
  Gauge,
  ListChecks,
  XCircle,
} from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from '../api';
import { percent, personName } from '../lib/format';
import { similarityPath, submissionPath } from '../lib/links';
import type { PageParams } from '../lib/query';
import { settled } from '../lib/settle';
import { useResultTable } from '../lib/useResultTable';
import { useReviewQueue } from '../lib/useReviewQueue';
import type {
  MatchFilters,
  Overview,
  ReferenceMatch,
  ReferenceMatchDetail,
  Review,
} from '../types';
import { BulkActionBar } from './BulkActionBar';
import {
  ComparePanes,
  ProblemLabel,
  ReviewControls,
  StepButtons,
} from './CompareDialog';
import { Consequences, DqMark } from './Contestant';
import { ExportCsv } from './ExportCsv';
import { ReferenceStatus } from './ReferenceStatus';
import { ReviewPill } from './ReviewPill';
import { SimilarityBar } from './SimilarityBar';

const PER_PAGE = 25;

/** Contestants whose code matches a reference solution, most similar first. */
export function ReferenceMatchesTable({
  contestId,
  overview,
  filters,
  onFiltersChange,
}: {
  contestId: number;
  overview: Overview;
  filters: MatchFilters;
  onFiltersChange: (next: MatchFilters) => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const queryClient = useQueryClient();
  const table = useResultTable(filters, 'matches');
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [rows, setRows] = useState<ReferenceMatch[]>([]);
  const queue = useReviewQueue(rows.map((r) => r.id));
  const { show } = queue;
  const [confirm, confirmDialog] = useConfirmDialog();

  const fetchMatches = useCallback(
    async (_api: unknown, page: PageParams) => {
      const result = await api.matches(filters, page);
      setRows(result.data);
      return result;
    },
    [api, filters],
  );

  const toggle = useCallback((id: number, on: boolean) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  }, []);

  const reviewSelected = useCallback(
    async (status: Review) => {
      const ids = [...selected];
      try {
        const data = await settled(api.reviewMatches(ids, status), t);
        toast.success(
          t(`dolos.matches.bulkDone.${status}`, {
            count: data?.data.updated ?? ids.length,
          }),
        );
      } finally {
        // As the pair list: a newer check may have replaced the selection.
        setSelected(new Set());
        void queryClient.invalidateQueries({ queryKey: keys.all(contestId) });
      }
    },
    [api, contestId, queryClient, selected, t],
  );

  const askReview = (status: Review) =>
    confirm({
      title: t(`dolos.matches.bulkTitle.${status}`),
      description: t(`dolos.matches.bulkConfirm.${status}`, {
        count: selected.size,
      }),
      confirmLabel: t(`dolos.matches.action.${status}`),
      destructive: status === 'confirmed',
      failureMessage: t('dolos.review.failed'),
      onConfirm: () => reviewSelected(status),
    });

  const columns = useMemo<DataTableColumn<ReferenceMatch>[]>(
    () => [
      {
        id: 'select',
        header: ({ table }) => {
          const ids = table
            .getRowModel()
            .rows.map((r) => (r.original as ReferenceMatch).id);
          const all = ids.length > 0 && ids.every((id) => selected.has(id));
          const some = ids.some((id) => selected.has(id));
          return (
            <Checkbox
              aria-label={t('dolos.pairs.selectPage')}
              checked={all ? true : some ? 'indeterminate' : false}
              onCheckedChange={() =>
                setSelected((prev) => {
                  const next = new Set(prev);
                  for (const id of ids) {
                    if (all) next.delete(id);
                    else next.add(id);
                  }
                  return next;
                })
              }
            />
          );
        },
        cell: ({ row }) => (
          <Checkbox
            aria-label={t('dolos.matches.select', {
              name: personName(
                row.original.username,
                row.original.display_name,
              ),
            })}
            checked={selected.has(row.original.id)}
            onCheckedChange={(checked) =>
              toggle(row.original.id, checked === true)
            }
          />
        ),
      },
      {
        id: 'contestant',
        header: t('dolos.matches.col.contestant'),
        cell: ({ row }) => (
          <div className="flex flex-col items-start gap-0.5">
            <button
              type="button"
              className="max-w-52 truncate whitespace-nowrap text-left font-medium text-foreground hover:text-primary"
              title={personName(
                row.original.username,
                row.original.display_name,
              )}
              onClick={() => show(row.original.id)}
            >
              {personName(row.original.username, row.original.display_name)} ·{' '}
              {t('dolos.analysis.version', { id: row.original.submission_id })}
            </button>
            <Link
              className="text-xs text-primary hover:underline"
              to={similarityPath(contestId, {
                tab: 'history',
                problemId: row.original.problem_id,
                userId: row.original.user_id,
              })}
            >
              {t('dolos.matches.versions', { count: row.original.versions })}
            </Link>
          </div>
        ),
      },
      {
        id: 'problem',
        header: t('dolos.pairs.col.problem'),
        cell: ({ row }) => (
          <span className="flex items-center gap-2">
            <ProblemLabel label={row.original.label ?? '?'} />
            <span className="max-w-48 truncate text-xs text-muted-foreground max-2xl:hidden">
              {row.original.title}
            </span>
          </span>
        ),
      },
      {
        id: 'reference',
        header: t('dolos.matches.col.reference'),
        cell: ({ row }) => (
          <span
            className="flex max-w-64 items-center gap-1.5 truncate text-xs text-muted-foreground"
            title={row.original.reference_label}
          >
            <Bot className="h-3.5 w-3.5 shrink-0" />
            <span className="truncate">
              {row.original.reference_label || t('dolos.references.unlabelled')}
            </span>
          </span>
        ),
      },
      {
        id: 'similarity',
        header: t('dolos.pairs.col.similarity'),
        cell: ({ row }) => (
          <SimilarityBar
            similarity={row.original.similarity}
            flagThreshold={overview.reference_flag_threshold}
          />
        ),
      },
      {
        id: 'longest',
        header: t('dolos.pairs.col.longest'),
        cell: ({ row }) => (
          <span className="tabular-nums text-sm">{row.original.longest}</span>
        ),
      },
      {
        id: 'review',
        header: t('dolos.pairs.col.review'),
        cell: ({ row }) => <MatchReview match={row.original} />,
      },
      {
        id: 'actions',
        pinEnd: true,
        header: '',
        cell: ({ row }) => (
          <div className="flex justify-end">
            <Button
              variant="outline"
              size="sm"
              className="h-7 gap-1 text-xs"
              onClick={() => show(row.original.id)}
            >
              <Columns2 className="h-3.5 w-3.5" />
              {t('dolos.pairs.compare')}
            </Button>
          </div>
        ),
      },
    ],
    [contestId, overview.reference_flag_threshold, selected, t, toggle],
  );

  const problemOptions = [
    { value: 'all', label: t('dolos.filter.allProblems') },
    ...overview.problems.map((p) => ({
      value: String(p.problem_id),
      label: `${p.label} · ${p.title}`,
    })),
  ];
  const reviewOptions = [
    { value: 'all', label: t('dolos.filter.anyReview') },
    { value: 'unreviewed', label: t('dolos.review.unreviewed') },
    { value: 'confirmed', label: t('dolos.matches.review.confirmed') },
    { value: 'dismissed', label: t('dolos.matches.review.dismissed') },
  ];
  const flag = overview.reference_flag_threshold;
  const similarityOptions = [
    {
      value: String(flag),
      label: t('dolos.filter.flagged', { percent: flag }),
    },
    ...[90, 50]
      .filter((p) => p !== flag)
      .map((p) => ({
        value: String(p),
        label: t('dolos.filter.atLeast', { percent: p }),
      })),
    {
      value: 'all',
      label: t('dolos.filter.allKept', { percent: overview.min_similarity }),
    },
  ];

  const setFilter = (next: MatchFilters) => {
    setSelected(new Set());
    onFiltersChange(next);
  };

  const active =
    filters.problemId != null ||
    filters.review !== 'unreviewed' ||
    filters.minSimilarity !== flag ||
    filters.userId != null;

  const toolbar = (
    <>
      <FilterDropdown
        icon={<ListChecks className="h-4 w-4" />}
        value={filters.problemId == null ? 'all' : String(filters.problemId)}
        options={problemOptions}
        onChange={(v) =>
          setFilter({
            ...filters,
            problemId: v === 'all' ? undefined : Number(v),
          })
        }
        className="w-auto max-w-72"
      />
      <FilterDropdown
        icon={<Filter className="h-4 w-4" />}
        value={filters.review ?? 'all'}
        options={reviewOptions}
        onChange={(v) =>
          setFilter({
            ...filters,
            review: v === 'all' ? undefined : (v as Review),
          })
        }
        className="w-auto"
      />
      <FilterDropdown
        icon={<Gauge className="h-4 w-4" />}
        value={
          filters.minSimilarity == null ? 'all' : String(filters.minSimilarity)
        }
        options={similarityOptions}
        onChange={(v) =>
          setFilter({
            ...filters,
            minSimilarity: v === 'all' ? undefined : Number(v),
          })
        }
        className="w-auto"
      />
      {active && (
        <Button
          variant="ghost"
          size="sm"
          className="h-8 text-xs"
          onClick={() =>
            setFilter({ minSimilarity: flag, review: 'unreviewed' })
          }
        >
          {t('dolos.filter.reset')}
        </Button>
      )}
    </>
  );

  const exportButton = (
    <ExportCsv
      contestId={contestId}
      kind="matches"
      query={table.query}
      selected={selected}
    />
  );

  return (
    <div className="space-y-3">
      <p className="text-xs text-muted-foreground">
        {t('dolos.analysis.matchesHint')}
      </p>
      <ReferenceStatus
        problems={overview.problems.filter(
          (p) =>
            filters.problemId == null || p.problem_id === filters.problemId,
        )}
      />
      <BulkActionBar
        selectedCount={selected.size}
        onClear={() => setSelected(new Set())}
      >
        <Button
          variant="destructive"
          size="sm"
          className="h-7 gap-1 text-xs"
          onClick={() => askReview('confirmed')}
        >
          <XCircle className="h-3.5 w-3.5" />
          {t('dolos.matches.action.confirmed')}
        </Button>
        <Button
          variant="outline"
          size="sm"
          className="h-7 gap-1 text-xs"
          onClick={() => askReview('dismissed')}
        >
          <CheckCircle2 className="h-3.5 w-3.5" />
          {t('dolos.matches.action.dismissed')}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          className="h-7 gap-1 text-xs"
          onClick={() => askReview('unreviewed')}
        >
          <CircleDashed className="h-3.5 w-3.5" />
          {t('dolos.bulk.action.unreviewed')}
        </Button>
      </BulkActionBar>

      <DataTable<ReferenceMatch>
        {...table.controls}
        columns={columns}
        queryKey={keys.matches(contestId, filters)}
        fetchFn={fetchMatches}
        searchable
        searchPlaceholder={t('dolos.matches.search')}
        defaultPerPage={PER_PAGE}
        emptyMessage={
          overview.problems.some((p) => p.reference_count > 0)
            ? t('dolos.matches.empty')
            : t('dolos.matches.noReferences')
        }
        toolbar={toolbar}
        actions={exportButton}
      />

      <ReferenceCompareDialog
        contestId={contestId}
        matchId={queue.open}
        flagThreshold={overview.reference_flag_threshold}
        onClose={queue.close}
        onPrev={queue.onPrev}
        onNext={queue.onNext}
      />
      {confirmDialog}
    </div>
  );
}

function MatchReview({ match }: { match: ReferenceMatch }) {
  const { t } = useTranslation();
  return (
    <span className="inline-flex flex-col items-start gap-1">
      <ReviewPill review={match.review} kind="reference" />
      {match.versions_changed && (
        <span className="min-w-40 text-xs text-muted-foreground">
          {t('dolos.matches.previous', {
            submission: match.reviewed_submission_id ?? '',
            reference: match.reviewed_reference_id ?? '',
            revision: match.reviewed_revision ?? '',
          })}
        </span>
      )}
    </span>
  );
}

/** A submission beside the reference it matches. */
export function ReferenceCompareDialog({
  contestId,
  matchId,
  flagThreshold,
  onClose,
  onPrev,
  onNext,
}: {
  contestId: number;
  matchId: number | null;
  flagThreshold: number;
  onClose: () => void;
  onPrev?: () => void;
  onNext?: () => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const query = useQuery({
    queryKey: keys.match(contestId, matchId ?? 0),
    queryFn: () => api.match(matchId ?? 0),
    enabled: matchId != null,
  });

  return (
    <Dialog open={matchId != null} onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="flex h-[92vh] w-[96vw] max-w-[1400px] flex-col gap-3 p-5 max-sm:p-4 sm:max-w-[1400px]">
        <QueryView
          query={query}
          failure={t('dolos.matches.loadFailed')}
          notFound={t('dolos.matches.notFound')}
        >
          {(detail) => (
            <MatchBody
              key={detail.match.id}
              contestId={contestId}
              detail={detail}
              flagThreshold={flagThreshold}
              onPrev={onPrev}
              onNext={onNext}
            />
          )}
        </QueryView>
        {query.data === undefined && (
          <DialogHeader className="sr-only">
            <DialogTitle>{t('dolos.compare.title')}</DialogTitle>
            <DialogDescription>
              {t('dolos.matches.description')}
            </DialogDescription>
          </DialogHeader>
        )}
      </DialogContent>
    </Dialog>
  );
}

function MatchBody({
  contestId,
  detail,
  flagThreshold,
  onPrev,
  onNext,
}: {
  contestId: number;
  detail: ReferenceMatchDetail;
  flagThreshold: number;
  onPrev?: () => void;
  onNext?: () => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const { match } = detail;
  const name = personName(match.username, match.display_name);
  const reference = match.reference_label || t('dolos.references.unlabelled');

  return (
    <>
      <DialogHeader className="space-y-1 text-left">
        <div className="flex flex-wrap items-center gap-2 pr-8">
          <ProblemLabel label={match.label} />
          <DialogTitle className="flex flex-wrap items-center gap-2 text-base">
            <span>{name}</span>
            <DqMark on={match.disqualified} />
            <ArrowLeftRight className="h-4 w-4 text-muted-foreground" />
            <span className="inline-flex items-center gap-1.5">
              <Bot className="h-4 w-4 text-muted-foreground" />
              {reference}
            </span>
          </DialogTitle>
          {match.best && <MatchReview match={match} />}
          <StepButtons onPrev={onPrev} onNext={onNext} />
        </div>
        <DialogDescription asChild>
          <div className="flex flex-wrap items-center gap-x-5 gap-y-1 text-sm text-muted-foreground">
            <SimilarityBar
              similarity={match.similarity}
              flagThreshold={flagThreshold}
            />
            <span>{match.title}</span>
            <span>
              {t('dolos.analysis.coverage', {
                left: percent(match.submission_share),
                right: percent(match.reference_share),
              })}
            </span>
            <span>{t('dolos.compare.longest', { count: match.longest })}</span>
            <span>{t('dolos.compare.overlap', { count: match.overlap })}</span>
          </div>
        </DialogDescription>
      </DialogHeader>

      {match.best ? (
        <ReviewControls
          contestId={contestId}
          review={match.review}
          note={match.note}
          save={(status, note) => api.reviewMatches([match.id], status, note)}
          kind="reference"
          onDismissed={onNext}
        />
      ) : (
        <Link
          className="text-sm text-primary hover:underline"
          to={similarityPath(contestId, {
            tab: 'matches',
            problemId: match.problem_id,
            userId: match.user_id,
          })}
        >
          {t('dolos.matches.reviewStrongest')}
        </Link>
      )}
      {match.best &&
        match.review === 'confirmed' &&
        !match.versions_changed && (
          <Consequences
            contestId={contestId}
            contestants={[
              { userId: match.user_id, name, disqualified: match.disqualified },
            ]}
            reason={t('dolos.matches.reason', {
              problem: match.label ?? match.title ?? '?',
              submission: match.submission_id,
            })}
          />
        )}

      <ComparePanes
        fragments={detail.fragments}
        left={{
          title: name,
          language: detail.left.language,
          href: submissionPath(contestId, match.submission_id),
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
