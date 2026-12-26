import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Checkbox,
  DataTable,
  type DataTableColumn,
  FilterDropdown,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import {
  Bot,
  CheckCircle2,
  CircleDashed,
  Columns2,
  Filter,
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
import type {
  FlaggedHabits,
  HabitFilters,
  HabitPage,
  HabitReason,
  Overview,
  Review,
} from '../types';
import { BulkActionBar } from './BulkActionBar';
import { ProblemLabel } from './CompareDialog';
import { DqMark } from './Contestant';
import { HabitsExport } from './HabitsExport';
import { ReferenceCompareDialog } from './ReferenceMatches';
import { ReviewPill } from './ReviewPill';
import { StructureCompareDialog } from './StructureCompare';

const PER_PAGE = 25;

/** A row is one contestant on one problem, and so is a decision. */
const rowKey = (row: FlaggedHabits) => `${row.problem_id}:${row.user_id}`;

/**
 * Submissions whose coding habits or structure look most like the contest's AI
 * references: contestants flagged on the most problems first.
 */
export function HabitsTable({
  contestId,
  overview,
  filters,
  onFiltersChange,
}: {
  contestId: number;
  overview: Overview;
  filters: HabitFilters;
  onFiltersChange: (next: HabitFilters) => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const table = useResultTable(filters, 'matches');
  const [page, setPage] = useState<HabitPage | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [likeness, setLikeness] = useState<number | null>(null);
  const queryClient = useQueryClient();
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [confirm, confirmDialog] = useConfirmDialog();

  const fetchHabits = useCallback(
    async (_api: unknown, params: PageParams) => {
      const result = await api.habits(filters, params);
      setPage(result);
      return result;
    },
    [api, filters],
  );

  const toggle = useCallback((key: string, on: boolean) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });
  }, []);

  const reviewSelected = useCallback(
    async (status: Review) => {
      const rows = [...selected].map(
        (key) => key.split(':').map(Number) as [number, number],
      );
      try {
        const data = await settled(api.reviewHabits(rows, status), t);
        toast.success(
          t(`dolos.habits.bulkDone.${status}`, {
            count: data?.data.updated ?? rows.length,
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
      description: t(
        status === 'unreviewed'
          ? 'dolos.habits.bulkConfirm.unreviewed'
          : `dolos.matches.bulkConfirm.${status}`,
        { count: selected.size },
      ),
      confirmLabel: t(`dolos.matches.action.${status}`),
      destructive: status === 'confirmed',
      failureMessage: t('dolos.review.failed'),
      onConfirm: () => reviewSelected(status),
    });

  const columns = useMemo<DataTableColumn<FlaggedHabits>[]>(
    () => [
      {
        id: 'select',
        header: ({ table }) => {
          const ids = table
            .getRowModel()
            .rows.map((r) => rowKey(r.original as FlaggedHabits));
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
            aria-label={t('dolos.habits.select', {
              name: personName(
                row.original.username,
                row.original.display_name,
              ),
              problem: row.original.label ?? '?',
            })}
            checked={selected.has(rowKey(row.original))}
            onCheckedChange={(checked) =>
              toggle(rowKey(row.original), checked === true)
            }
          />
        ),
      },
      {
        id: 'contestant',
        header: t('dolos.matches.col.contestant'),
        cell: ({ row }) => {
          const name = personName(
            row.original.username,
            row.original.display_name,
          );
          return (
            <div className="flex flex-col items-start gap-0.5">
              <span className="flex items-center gap-1.5">
                <Link
                  className="max-w-52 truncate whitespace-nowrap font-medium text-foreground hover:text-primary"
                  title={name}
                  to={submissionPath(contestId, row.original.submission_id)}
                >
                  {name} ·{' '}
                  {t('dolos.analysis.version', {
                    id: row.original.submission_id,
                  })}
                </Link>
                <DqMark on={row.original.disqualified} />
              </span>
              <Link
                className="text-xs text-primary hover:underline"
                to={similarityPath(contestId, {
                  tab: 'habits',
                  userId: row.original.user_id,
                })}
              >
                {t('dolos.habits.problems', { count: row.original.problems })}
              </Link>
            </div>
          );
        },
      },
      {
        id: 'problem',
        header: t('dolos.pairs.col.problem'),
        cell: ({ row }) => (
          <span className="flex items-center gap-2">
            <ProblemLabel label={row.original.label ?? '?'} />
            <span className="whitespace-nowrap text-xs text-muted-foreground">
              {t('dolos.habits.versions', { count: row.original.versions })}
            </span>
          </span>
        ),
      },
      {
        id: 'score',
        header: t('dolos.habits.col.score'),
        cell: ({ row }) => (
          <span className="tabular-nums text-sm">
            {row.original.score?.toFixed(1)}
          </span>
        ),
      },
      {
        id: 'reasons',
        header: t('dolos.habits.col.reasons'),
        cell: ({ row }) => (
          <div className="flex min-w-56 max-w-xl flex-col items-start gap-1">
            <Direct contestId={contestId} flagged={row.original} />
            <Structure flagged={row.original} onCompare={setLikeness} />
            <Reasons reasons={row.original.reasons} />
          </div>
        ),
      },
      {
        id: 'review',
        header: t('dolos.pairs.col.review'),
        cell: ({ row }) => (
          <span className="inline-flex flex-col items-start gap-1">
            <ReviewPill review={row.original.review} kind="reference" />
            {row.original.review_changed && (
              <span className="text-xs text-muted-foreground">
                {t('dolos.habits.reviewedEarlier')}
              </span>
            )}
          </span>
        ),
      },
      {
        id: 'reference',
        header: t('dolos.habits.col.reference'),
        cell: ({ row }) => {
          const { match_id: matchId, reference_similarity: similarity } =
            row.original;
          if (matchId == null || similarity == null) return null;
          return (
            <Button
              variant="outline"
              size="sm"
              className="h-7 gap-1 text-xs"
              aria-label={t('dolos.habits.compare')}
              onClick={() => setOpen(matchId)}
            >
              <Columns2 className="h-3.5 w-3.5" />
              {percent(similarity)}
            </Button>
          );
        },
      },
    ],
    [contestId, selected, t, toggle],
  );

  const setFilter = (next: HabitFilters) => {
    setSelected(new Set());
    onFiltersChange(next);
  };
  const reviewOptions = [
    { value: 'all', label: t('dolos.filter.anyReview') },
    { value: 'unreviewed', label: t('dolos.review.unreviewed') },
    { value: 'confirmed', label: t('dolos.matches.review.confirmed') },
    { value: 'dismissed', label: t('dolos.matches.review.dismissed') },
  ];

  const problemOptions = [
    { value: 'all', label: t('dolos.filter.allProblems') },
    ...overview.problems.map((p) => ({
      value: String(p.problem_id),
      label: `${p.label} · ${p.title}`,
    })),
  ];

  const toolbar = (
    <div className="flex flex-wrap items-center gap-2 max-sm:w-full">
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
      {(filters.problemId != null ||
        filters.userId != null ||
        filters.review !== 'unreviewed') && (
        <Button
          variant="ghost"
          size="sm"
          className="h-9 text-xs"
          onClick={() => setFilter({ review: 'unreviewed' })}
        >
          {t('dolos.filter.reset')}
        </Button>
      )}
    </div>
  );

  const profile = page?.profile;

  return (
    <div className="space-y-3">
      <p className="text-xs text-muted-foreground">
        {t('dolos.habits.hint')}
        {profile?.fitted &&
          ' ' +
            t('dolos.habits.profile', {
              model: profile.model_programs,
              field: profile.field_programs,
              oneIn: page?.flag_one_in ?? 0,
            })}
        {page &&
          page.structure_problems < overview.problems.length &&
          ' ' +
            t('dolos.habits.structureCoverage', {
              count: page.structure_problems,
              total: overview.problems.length,
              references: page.structure_needs.references,
              submissions: page.structure_needs.submissions,
            })}
        {profile &&
          !profile.fitted &&
          ' ' +
            t('dolos.habits.needReferences', {
              needed: profile.needed_programs,
              count: profile.model_programs,
            })}
      </p>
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
      <DataTable<FlaggedHabits>
        {...table.controls}
        columns={columns}
        queryKey={keys.habits(contestId, filters)}
        fetchFn={fetchHabits}
        searchable
        searchPlaceholder={t('dolos.matches.search')}
        defaultPerPage={PER_PAGE}
        emptyMessage={t('dolos.habits.empty')}
        toolbar={toolbar}
        actions={
          <HabitsExport
            contestId={contestId}
            filters={filters}
            search={table.controls.state.search ?? ''}
            selected={selected}
            rowKey={rowKey}
          />
        }
      />
      <ReferenceCompareDialog
        contestId={contestId}
        matchId={open}
        flagThreshold={overview.reference_flag_threshold}
        onClose={() => setOpen(null)}
      />
      <StructureCompareDialog
        contestId={contestId}
        submissionId={likeness}
        onClose={() => setLikeness(null)}
      />
      {confirmDialog}
    </div>
  );
}

/**
 * What a person can check by eye in a flagged submission: a word hidden in
 * the statement that it repeats, a comment an assistant wrote to the person
 * it answered, and the earlier copy whose comments this one is stripped of.
 */
function Direct({
  contestId,
  flagged,
}: {
  contestId: number;
  flagged: FlaggedHabits;
}) {
  const { t } = useTranslation();
  const { marker, note, stripped_from: strippedFrom } = flagged;
  if (marker == null && note == null && strippedFrom == null) return null;
  return (
    <ul className="flex flex-col items-start gap-1 text-xs">
      {marker != null && (
        <li className="font-medium text-destructive">
          {t('dolos.habits.marker')}{' '}
          <code className="break-all font-normal text-foreground">
            {marker}
          </code>
        </li>
      )}
      {note != null && (
        <li className="flex max-w-full flex-col gap-0.5">
          <span className="font-medium text-destructive">
            {t('dolos.habits.note')}
          </span>
          <q
            className="line-clamp-2 break-words font-mono text-muted-foreground"
            title={note}
          >
            {note}
          </q>
        </li>
      )}
      {strippedFrom != null && (
        <li className="font-medium text-destructive">
          {t('dolos.habits.stripped')}{' '}
          <Link
            className="font-normal text-primary hover:underline"
            to={submissionPath(contestId, strippedFrom)}
          >
            {t('dolos.analysis.version', { id: strippedFrom })}
          </Link>
        </li>
      )}
    </ul>
  );
}

/**
 * The AI reference the submission is built most like, which opens the two
 * side by side.
 */
function Structure({
  flagged,
  onCompare,
}: {
  flagged: FlaggedHabits;
  onCompare: (submissionId: number) => void;
}) {
  const { t } = useTranslation();
  const { structure } = flagged;
  if (structure == null) return null;
  const reference =
    structure.reference_label || t('dolos.references.unlabelled');
  return (
    <button
      type="button"
      className="flex max-w-full items-center gap-1.5 text-left text-xs hover:text-primary"
      onClick={() => onCompare(structure.submission_id)}
    >
      <Bot className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
      <span className="min-w-0 break-words">
        <span className="font-medium">
          {t('dolos.habits.structure', { reference })}
        </span>{' '}
        <span className="whitespace-nowrap text-muted-foreground">
          {t('dolos.habits.structureAlike', {
            share: percent(structure.alike),
          })}
        </span>
      </span>
    </button>
  );
}

/** The habits behind a flag, as chips: shown ones, then absent ones. */
function Reasons({ reasons }: { reasons: HabitReason[] }) {
  const { t } = useTranslation();
  return (
    <ul className="flex flex-wrap gap-1">
      {reasons.map((reason) => {
        const habit = t(`dolos.habit.${reason.habit}`);
        return (
          <li
            key={reason.habit}
            className={
              reason.shown
                ? 'rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-xs'
                : 'rounded border border-dashed border-border px-1.5 py-0.5 font-mono text-xs text-muted-foreground'
            }
          >
            {reason.shown ? habit : t('dolos.habits.absent', { habit })}
          </li>
        );
      })}
    </ul>
  );
}
