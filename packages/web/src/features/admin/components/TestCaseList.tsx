import { useApiClient } from '@broccoli/web-sdk/api';
import { useDebouncedValue } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Badge,
  BulkActionBar,
  Button,
  Checkbox,
  Input,
  PaginatedList,
  QueryView,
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
import { Pencil, Plus, Search, Trash2, Upload } from 'lucide-react';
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

/**
 * A problem's test cases, a page at a time and searchable by label or
 * description, with their create, edit, bulk upload and delete actions.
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
  const query = useDebouncedValue(search.trim(), 300);
  // The page belongs to the search it was chosen in: a new search starts on
  // the first page.
  const [paging, setPaging] = useState({ query, page: 1 });
  const page = paging.query === query ? paging.page : 1;
  const setPage = useCallback(
    (next: number) => setPaging({ query, page: next }),
    [query],
  );

  const testCasesQuery = useQuery({
    queryKey: [...testCasesQueryKey(problemId), { page, query }],
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/problems/{id}/test-cases', {
        params: {
          path: { id: problemId },
          query: { page, per_page: PER_PAGE, search: query || undefined },
        },
      });
      if (error) throw error;
      return data;
    },
    placeholderData: keepPreviousData,
  });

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
      <div className="flex flex-wrap items-center gap-2">
        <div className="relative mr-auto w-full max-w-xs">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            type="search"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder={t('admin.testCases.search')}
            aria-label={t('admin.testCases.search')}
            className="h-8 pl-8 text-sm"
          />
        </div>
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() => setBulkUploadOpen(true)}
        >
          <Upload className="h-4 w-4 mr-1" />
          {t('admin.testCases.bulkUpload.button')}
        </Button>
        <Button type="button" size="sm" onClick={() => openForm()}>
          <Plus className="h-4 w-4 mr-1" />
          {t('admin.testCases.create')}
        </Button>
      </div>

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
                    {pickedHere.length > 0 && (
                      <div className="border-b p-2">
                        <BulkActionBar
                          selectedCount={pickedHere.length}
                          onClear={() => setPicked(new Set())}
                        >
                          <Button
                            type="button"
                            variant="outline"
                            className="h-8 gap-1 text-destructive hover:text-destructive"
                            onClick={() =>
                              confirmDeletePicked(pickedHere.map((tc) => tc.id))
                            }
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                            {t('admin.delete')}
                          </Button>
                        </BulkActionBar>
                      </div>
                    )}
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
                            <td className="px-3 py-2">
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
                            <td className="px-3 py-2 text-muted-foreground">
                              {tc.position + 1}
                            </td>
                            <td className="px-3 py-2">
                              <code className="text-xs font-semibold text-foreground/90">
                                {tc.label || `#${tc.id}`}
                              </code>
                            </td>
                            <td className="px-3 py-2">
                              <code className="text-xs bg-muted px-1.5 py-0.5 rounded break-all">
                                {tc.input_preview || '-'}
                              </code>
                            </td>
                            <td className="px-3 py-2">
                              <code className="text-xs bg-muted px-1.5 py-0.5 rounded break-all">
                                {tc.output_preview || '-'}
                              </code>
                            </td>
                            <td className="px-3 py-2 text-center">
                              {tc.score}
                            </td>
                            <td className="px-3 py-2 text-center">
                              {tc.is_sample && (
                                <Badge variant="secondary">
                                  {t('admin.testCases.sample')}
                                </Badge>
                              )}
                            </td>
                            <td className="px-3 py-2 text-right">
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
