import { useApiClient } from '@broccoli/web-sdk/api';
import { useDebouncedValue } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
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
import {
  keepPreviousData,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query';
import { Eye, Pencil, Plus, Trash2, Upload } from 'lucide-react';
import { useCallback, useState } from 'react';
import { toast } from 'sonner';

import { TestCaseBulkUploadDialog } from '@/features/admin/components/TestCaseBulkUploadDialog';
import { TestCaseFormDialog } from '@/features/admin/components/TestCaseFormDialog';
import {
  invalidateProblemTestCases,
  testCasesQueryKey,
} from '@/features/admin/hooks/test-case-queries';
import { useTestDataWrite } from '@/features/admin/hooks/use-test-data-write';

/** Test cases on a page of the list. */
const PER_PAGE = 20;
/** The most test cases one request lists. */
const MAX_PER_PAGE = 100;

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
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  const [sendTestDataWrite, configBreakDialog] = useTestDataWrite();
  const [formOpen, setFormOpen] = useState(false);
  const [bulkUploadOpen, setBulkUploadOpen] = useState(false);
  const [editingId, setEditingId] = useState<number | undefined>();
  // Picked test cases; ones deleted elsewhere drop out as the list reloads.
  const [picked, setPicked] = useState<ReadonlySet<number>>(() => new Set());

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
  const listQuery = (pageNumber: number, perPage: number) => ({
    page: pageNumber,
    per_page: perPage,
    search: query || undefined,
    is_sample: kind === 'all' ? undefined : kind === 'samples',
  });

  const testCasesQuery = useQuery({
    queryKey: [...testCasesQueryKey(problemId), { page, query, kind }],
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/problems/{id}/test-cases', {
        params: {
          path: { id: problemId },
          query: listQuery(page, PER_PAGE),
        },
      });
      if (error) throw error;
      return data;
    },
    placeholderData: keepPreviousData,
  });
  const total = testCasesQuery.data?.pagination.total;

  /** Every test case the filters match, on all pages. */
  async function pickMatching() {
    const ids: number[] = [];
    for (let next = 1; ; next++) {
      const { data, error } = await apiClient.GET('/problems/{id}/test-cases', {
        params: {
          path: { id: problemId },
          query: listQuery(next, MAX_PER_PAGE),
        },
      });
      if (error) {
        toast.error(t('admin.testCases.loadFailed'));
        return;
      }
      ids.push(...data.data.map((tc) => tc.id));
      if (next >= data.pagination.total_pages) break;
    }
    togglePicked(ids, true);
  }

  async function updatePicked(change: { score?: number; is_sample?: boolean }) {
    const ids = [...picked];
    const result = await sendTestDataWrite((force) =>
      apiClient.PATCH('/problems/{id}/test-cases/bulk', {
        params: { path: { id: problemId }, query: { force } },
        body: { test_case_ids: ids, ...change },
      }),
    );
    if (result === null) return;
    if (result.error) {
      toast.error(t('admin.testCases.bulkUpdateFailed'));
      return;
    }
    toast.success(
      t('admin.testCases.bulkUpdated', { count: result.data.updated }),
    );
    invalidateProblemTestCases(queryClient, problemId);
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
        toast.success(t('toast.testCase.deleted'));
        invalidateProblemTestCases(queryClient, problemId);
      },
    });
  }

  function confirmDeletePicked(ids: number[]) {
    const count = ids.length;
    confirm({
      title: t('admin.testCases.bulkDeleteTitle', { count }),
      description: t('admin.testCases.deleteKeepsResults'),
      confirmLabel: t('admin.testCases.bulkDeleteAction', { count }),
      destructive: true,
      failureMessage: t('toast.testCase.deleteError'),
      onConfirm: async () => {
        const result = await sendTestDataWrite((force) =>
          apiClient.DELETE('/problems/{id}/test-cases/bulk', {
            params: { path: { id: problemId }, query: { force } },
            body: { test_case_ids: ids },
          }),
        );
        if (result === null) return;
        if (result.error) throw result.error;
        toast.success(
          t('admin.testCases.bulkDeleted', { count: result.data.deleted }),
        );
        setPicked(new Set());
        invalidateProblemTestCases(queryClient, problemId);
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
          onClick={() => void updatePicked({ is_sample: true })}
        >
          {t('admin.testCases.markSample')}
        </Button>
        <Button
          type="button"
          variant="outline"
          className="h-8"
          onClick={() => void updatePicked({ is_sample: false })}
        >
          {t('admin.testCases.markHidden')}
        </Button>
        <SetScoreButton onApply={(score) => updatePicked({ score })} />
        <Button
          type="button"
          variant="outline"
          className="h-8 gap-1 text-destructive hover:text-destructive"
          onClick={() => confirmDeletePicked([...picked])}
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
      />
      {confirmDialog}
      {configBreakDialog}
    </div>
  );
}

/** Sets one score on every selected test case. */
function SetScoreButton({
  onApply,
}: {
  onApply: (score: number) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [score, setScore] = useState('');
  const value = Number(score);
  const valid = score.trim() !== '' && Number.isInteger(value) && value >= 0;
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
            void onApply(value).then(() => setOpen(false));
          }}
        >
          <Input
            type="number"
            min={0}
            max={10000}
            value={score}
            onChange={(event) => setScore(event.target.value)}
            aria-label={t('admin.testCases.field.score')}
            className="h-8"
            autoFocus
          />
          <Button type="submit" className="h-8" disabled={!valid}>
            {t('admin.testCases.setScoreApply')}
          </Button>
        </form>
      </PopoverContent>
    </Popover>
  );
}
