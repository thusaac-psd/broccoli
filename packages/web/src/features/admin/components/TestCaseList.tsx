import {
  API_LIMITS,
  parseApiError,
  TranslatedError,
  useApiClient,
} from '@broccoli/web-sdk/api';
import {
  SubmitEnded,
  useAsyncSubmit,
  useDebouncedValue,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  Badge,
  BulkActionBar,
  Button,
  Checkbox,
  FilterBar,
  FilterDropdown,
  Input,
  PaginatedList,
  Popover,
  PopoverContent,
  PopoverTrigger,
  QueryView,
  SearchInput,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { Eye, Pencil, Plus, Trash2, Upload } from 'lucide-react';
import { useCallback, useState } from 'react';

import { TestCaseBulkUploadDialog } from '@/features/admin/components/TestCaseBulkUploadDialog';
import { TestCaseFormDialog } from '@/features/admin/components/TestCaseFormDialog';
import { testCasesQueryKey } from '@/features/admin/hooks/test-case-queries';
import { useTestDataWrite } from '@/features/admin/hooks/use-test-data-write';
import { useSavedJudgingToast } from '@/features/submission/hooks/use-saved-judging-toast';

/** Test cases on a page of the list. */
const PER_PAGE = 20;

/** The most test cases one bulk request changes. */
const BULK_MAX = 1000;

interface ListFilters {
  search?: string;
  is_sample?: boolean;
}

type SampleFilter = 'all' | 'samples' | 'hidden';

/**
 * A problem's test cases, a page at a time, searchable by label or
 * description and filtered to samples or hidden tests, with their create,
 * edit and bulk upload actions and bulk edits of a selection that may span
 * pages.
 */
export function TestCaseList({ problemId }: { problemId: number }) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const toastSaved = useSavedJudgingToast();
  const [confirm, confirmDialog] = useConfirmDialog();
  const [sendTestDataWrite, configBreakDialog] = useTestDataWrite();
  const [formOpen, setFormOpen] = useState(false);
  const [bulkUploadOpen, setBulkUploadOpen] = useState(false);
  const [editingId, setEditingId] = useState<number | undefined>();
  // Picked test cases; ones deleted elsewhere drop out once an action on
  // them is refused for it.
  const [picked, setPicked] = useState<ReadonlySet<number>>(() => new Set());

  const updating = useAsyncSubmit();
  const picking = useAsyncSubmit();

  const [search, setSearch] = useState('');
  const [kind, setKind] = useState<SampleFilter>('all');
  const query = useDebouncedValue(search.trim(), 300);
  const filterKey = `${kind}:${query}`;
  // The page belongs to the filters it was chosen under: new filters start
  // on the first page.
  const [paging, setPaging] = useState({ filterKey, page: 1 });
  const page = paging.filterKey === filterKey ? paging.page : 1;
  const setPage = useCallback(
    (next: number) => setPaging({ filterKey, page: next }),
    [filterKey],
  );
  const filters: ListFilters = {
    search: query || undefined,
    is_sample: kind === 'all' ? undefined : kind === 'samples',
  };

  const testCasesQuery = useQuery({
    queryKey: [...testCasesQueryKey(problemId), { page, query, kind }],
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/problems/{id}/test-cases', {
        params: {
          path: { id: problemId },
          query: { page, per_page: PER_PAGE, ...filters },
        },
      });
      if (error) throw error;
      return data;
    },
    placeholderData: keepPreviousData,
  });
  const total = testCasesQuery.data?.pagination.total;

  /** The id of every test case `filters` match, on all pages. */
  async function fetchIds(filters: ListFilters): Promise<number[]> {
    const ids: number[] = [];
    for (let next = 1; ; next++) {
      const { data, error } = await apiClient.GET('/problems/{id}/test-cases', {
        params: {
          path: { id: problemId },
          query: { page: next, per_page: API_LIMITS.pageMax, ...filters },
        },
      });
      if (error) throw error;
      ids.push(...data.data.map((tc) => tc.id));
      if (next >= data.pagination.total_pages) return ids;
    }
  }

  /** Picks every test case the filters match, on all pages. */
  const pickMatching = () =>
    picking.submit(async () => {
      togglePicked(await fetchIds(filters), true);
    }, t('admin.testCases.loadFailed'));

  /** Changes every picked test case, answering whether it did. */
  const updatePicked = (change: { score?: number; is_sample?: boolean }) =>
    updating.submit(async () => {
      const updated = await writePicked((ids, force) =>
        apiClient
          .PATCH('/problems/{id}/test-cases/bulk', {
            params: { path: { id: problemId }, query: { force } },
            body: { test_case_ids: ids, ...change },
          })
          .then(({ data, error }) => ({ count: data?.updated, error })),
      );
      if (updated === null) throw new SubmitEnded();
      toastSaved(
        problemId,
        t('admin.testCases.bulkUpdated', { count: updated }),
      );
    }, t('admin.testCases.bulkUpdateFailed'));

  /**
   * Runs a bulk write on every picked test case, as many at a time as one
   * request takes, and answers how many it changed, or null when the user
   * keeps the test data as it is. A write the server refuses part way leaves
   * the requests before it done, so the list is read again however it ends.
   */
  async function writePicked(
    write: (
      ids: number[],
      force: boolean,
    ) => Promise<{ count?: number; error?: unknown }>,
  ): Promise<number | null> {
    const waiting = [...picked];
    let changed = 0;
    try {
      const result = await sendTestDataWrite(async (force) => {
        while (waiting.length > 0) {
          const ids = waiting.slice(0, BULK_MAX);
          const { count, error } = await write(ids, force);
          if (error) return { error };
          changed += count ?? 0;
          waiting.splice(0, ids.length);
        }
        return {};
      });
      if (result === null) return null;
      if (result.error) throw result.error;
      return changed;
    } catch (error) {
      if (parseApiError(error)?.code !== 'NOT_FOUND') throw error;
      const gone = await dropGone();
      if (gone === 0) throw error;
      throw new TranslatedError(
        t('admin.testCases.pickedGone', { count: gone }),
      );
    } finally {
      void announceChange('test-cases', { problem: problemId });
    }
  }

  /** Unpicks what the problem no longer has, answering how many. */
  async function dropGone(): Promise<number> {
    const present = new Set(await fetchIds({}));
    const gone = [...picked].filter((id) => !present.has(id));
    togglePicked(gone, false);
    return gone.length;
  }

  function openForm(testCaseId?: number) {
    setEditingId(testCaseId);
    setFormOpen(true);
  }

  function confirmDelete(testCaseId: number) {
    confirm({
      title: t('admin.deleteConfirm'),
      description: t('admin.testCases.deleteKeepsResults'),
      confirmLabel: t('admin.delete'),
      destructive: true,
      failureMessage: t('toast.testCase.deleteError'),
      onConfirm: async () => {
        const result = await sendTestDataWrite((force) =>
          apiClient.DELETE('/problems/{id}/test-cases/{tc_id}', {
            params: {
              path: { id: problemId, tc_id: testCaseId },
              query: { force },
            },
          }),
        );
        if (result === null) return;
        if (result.error) throw result.error;
        togglePicked([testCaseId], false);
        toastSaved(problemId, t('toast.testCase.deleted'));
        void announceChange('test-cases', { problem: problemId });
      },
    });
  }

  function confirmDeletePicked() {
    const count = picked.size;
    confirm({
      title: t('admin.testCases.bulkDeleteTitle', { count }),
      description: t('admin.testCases.deleteKeepsResults'),
      confirmLabel: t('admin.testCases.bulkDeleteAction', { count }),
      destructive: true,
      failureMessage: t('toast.testCase.deleteError'),
      onConfirm: async () => {
        const deleted = await writePicked((ids, force) =>
          apiClient
            .DELETE('/problems/{id}/test-cases/bulk', {
              params: { path: { id: problemId }, query: { force } },
              body: { test_case_ids: ids },
            })
            .then(({ data, error }) => {
              if (data) togglePicked(ids, false);
              return { count: data?.deleted, error };
            }),
        );
        if (deleted === null) return;
        toastSaved(
          problemId,
          t('admin.testCases.bulkDeleted', { count: deleted }),
        );
      },
    });
  }

  const togglePicked = (ids: number[], checked: boolean) =>
    setPicked((prev) => {
      const next = new Set(prev);
      for (const id of ids) {
        if (checked) next.add(id);
        else next.delete(id);
      }
      return next;
    });

  return (
    <div className="space-y-3">
      <FilterBar
        search={
          <SearchInput
            type="search"
            value={search}
            onChange={setSearch}
            placeholder={t('admin.testCases.search')}
          />
        }
        active={kind !== 'all'}
        onClear={() => setKind('all')}
        actions={
          <>
            <Button
              type="button"
              variant="outline"
              className="h-8"
              onClick={() => setBulkUploadOpen(true)}
            >
              <Upload className="mr-1 h-4 w-4" />
              {t('admin.testCases.bulkUpload.button')}
            </Button>
            <Button type="button" className="h-8" onClick={() => openForm()}>
              <Plus className="mr-1 h-4 w-4" />
              {t('admin.testCases.create')}
            </Button>
          </>
        }
      >
        <FilterDropdown
          icon={<Eye className="h-4 w-4" />}
          value={kind}
          options={[
            { value: 'all', label: t('admin.testCases.filter.all') },
            { value: 'samples', label: t('admin.testCases.filter.samples') },
            { value: 'hidden', label: t('admin.testCases.filter.hidden') },
          ]}
          onChange={(next) => setKind(next as SampleFilter)}
        />
      </FilterBar>

      <BulkActionBar
        selectedCount={picked.size}
        matchingCount={total}
        onSelectAllMatching={() => void pickMatching()}
        onClear={() => setPicked(new Set())}
      >
        <Button
          type="button"
          variant="outline"
          className="h-8"
          disabled={updating.submitting}
          onClick={() => void updatePicked({ is_sample: true })}
        >
          {t('admin.testCases.markSample')}
        </Button>
        <Button
          type="button"
          variant="outline"
          className="h-8"
          disabled={updating.submitting}
          onClick={() => void updatePicked({ is_sample: false })}
        >
          {t('admin.testCases.markHidden')}
        </Button>
        <SetScoreButton
          disabled={updating.submitting}
          onApply={(score) => updatePicked({ score })}
        />
        <Button
          type="button"
          variant="outline"
          className="h-8 gap-1 text-destructive hover:text-destructive"
          onClick={() => confirmDeletePicked()}
        >
          <Trash2 className="h-3.5 w-3.5" />
          {t('admin.delete')}
        </Button>
      </BulkActionBar>

      <div>
        <QueryView
          query={testCasesQuery}
          loading={
            <div className="rounded-md border py-8 text-center text-muted-foreground">
              {t('common.loading')}
            </div>
          }
          failure={t('admin.testCases.loadFailed')}
          isEmpty={(result) => result.pagination.total === 0}
          empty={
            <div className="rounded-md border py-8 text-center text-sm text-muted-foreground">
              {query
                ? t('admin.testCases.noMatch', { query })
                : kind !== 'all'
                  ? t('admin.testCases.noneOfKind')
                  : t('admin.testCases.empty')}
            </div>
          }
        >
          {(result) => (
            <PaginatedList
              items={result.data}
              pagination={result.pagination}
              onPageChange={setPage}
              loading={testCasesQuery.isPlaceholderData}
            >
              {(testCases) => {
                const pickedHere = testCases.filter((tc) => picked.has(tc.id));
                const allPicked = pickedHere.length === testCases.length;
                return (
                  <div className="overflow-x-auto rounded-md border">
                    <table className="w-full text-sm">
                      <thead>
                        <tr className={TABLE_HEAD_ROW}>
                          <th className={cn(TABLE_HEAD_CELL, 'w-10')}>
                            <Checkbox
                              aria-label={t('admin.testCases.selectAll')}
                              checked={
                                allPicked
                                  ? true
                                  : pickedHere.length > 0
                                    ? 'indeterminate'
                                    : false
                              }
                              onCheckedChange={(checked) =>
                                togglePicked(
                                  testCases.map((tc) => tc.id),
                                  checked === true,
                                )
                              }
                              className="align-middle"
                            />
                          </th>
                          <th className={cn(TABLE_HEAD_CELL, 'w-12')}>
                            {t('admin.testCases.field.position')}
                          </th>
                          <th className={cn(TABLE_HEAD_CELL, 'w-32')}>
                            {t('admin.testCases.field.label')}
                          </th>
                          <th className={TABLE_HEAD_CELL}>
                            {t('admin.testCases.field.input')}
                          </th>
                          <th className={TABLE_HEAD_CELL}>
                            {t('admin.testCases.field.expectedOutput')}
                          </th>
                          <th
                            className={cn(TABLE_HEAD_CELL, 'text-center w-20')}
                          >
                            {t('admin.testCases.field.score')}
                          </th>
                          <th
                            className={cn(TABLE_HEAD_CELL, 'text-center w-20')}
                          >
                            {t('admin.testCases.field.sample')}
                          </th>
                          <th className={cn(TABLE_HEAD_CELL, 'w-20')} />
                        </tr>
                      </thead>
                      <tbody>
                        {testCases.map((tc) => (
                          <tr
                            key={tc.id}
                            aria-selected={picked.has(tc.id)}
                            className={`border-b last:border-0 hover:bg-muted/30 ${
                              picked.has(tc.id) ? 'bg-primary/5' : ''
                            }`}
                          >
                            <td className="px-3 py-1.5">
                              <Checkbox
                                aria-label={t('table.selectRow', {
                                  name: tc.label || `#${tc.id}`,
                                })}
                                checked={picked.has(tc.id)}
                                onCheckedChange={(checked) =>
                                  togglePicked([tc.id], checked === true)
                                }
                                className="align-middle"
                              />
                            </td>
                            <td className="px-3 py-1.5 text-muted-foreground">
                              {tc.position + 1}
                            </td>
                            <td className="px-3 py-1.5">
                              <code className="text-xs font-semibold text-foreground/90">
                                {tc.label || `#${tc.id}`}
                              </code>
                            </td>
                            <td className="px-3 py-1.5">
                              <code className="inline-block max-w-40 truncate whitespace-pre rounded bg-muted px-1.5 py-0.5 align-middle text-xs sm:max-w-64">
                                {tc.input_preview || '-'}
                              </code>
                            </td>
                            <td className="px-3 py-1.5">
                              <code className="inline-block max-w-40 truncate whitespace-pre rounded bg-muted px-1.5 py-0.5 align-middle text-xs sm:max-w-64">
                                {tc.output_preview || '-'}
                              </code>
                            </td>
                            <td className="px-3 py-1.5 text-center">
                              {tc.score}
                            </td>
                            <td className="px-3 py-1.5 text-center">
                              {tc.is_sample && (
                                <Badge variant="secondary">
                                  {t('admin.testCases.sample')}
                                </Badge>
                              )}
                            </td>
                            <td className="px-3 py-1.5 text-right">
                              <div className="flex items-center justify-end gap-1">
                                <Button
                                  type="button"
                                  variant="ghost"
                                  size="icon"
                                  className="h-7 w-7"
                                  aria-label={t('admin.edit')}
                                  onClick={() => openForm(tc.id)}
                                >
                                  <Pencil className="h-3.5 w-3.5" />
                                </Button>
                                <Button
                                  type="button"
                                  variant="ghost"
                                  size="icon"
                                  className="h-7 w-7 text-destructive hover:text-destructive"
                                  aria-label={t('admin.delete')}
                                  onClick={() => confirmDelete(tc.id)}
                                >
                                  <Trash2 className="h-3.5 w-3.5" />
                                </Button>
                              </div>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                );
              }}
            </PaginatedList>
          )}
        </QueryView>
      </div>

      <TestCaseFormDialog
        problemId={problemId}
        testCaseId={editingId}
        open={formOpen}
        onOpenChange={setFormOpen}
      />
      <TestCaseBulkUploadDialog
        problemId={problemId}
        open={bulkUploadOpen}
        onOpenChange={setBulkUploadOpen}
        // An upload may have replaced the picked test cases with new ones.
        onUploaded={() => setPicked(new Set())}
      />
      {confirmDialog}
      {configBreakDialog}
    </div>
  );
}

/** Sets one score on every selected test case. */
function SetScoreButton({
  disabled,
  onApply,
}: {
  disabled: boolean;
  /** Answers whether the score was set. */
  onApply: (score: number) => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [score, setScore] = useState('');
  const value = Number(score);
  const valid =
    score.trim() !== '' &&
    Number.isInteger(value) &&
    value >= 0 &&
    value <= API_LIMITS.testCaseScoreMax;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button type="button" variant="outline" className="h-8">
          {t('admin.testCases.setScore')}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-56 p-3">
        <form
          className="flex items-center gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            if (!valid) return;
            void onApply(value).then((applied) => {
              if (applied) setOpen(false);
            });
          }}
        >
          <Input
            type="number"
            min={0}
            max={API_LIMITS.testCaseScoreMax}
            value={score}
            onChange={(event) => setScore(event.target.value)}
            aria-label={t('admin.testCases.field.score')}
            className="h-8"
            autoFocus
          />
          <Button type="submit" className="h-8" disabled={!valid || disabled}>
            {t('admin.testCases.setScoreApply')}
          </Button>
        </form>
      </PopoverContent>
    </Popover>
  );
}
