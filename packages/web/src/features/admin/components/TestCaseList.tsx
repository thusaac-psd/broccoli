import { useApiClient } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Badge,
  Button,
  PaginatedList,
  QueryView,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Pencil, Plus, Trash2, Upload } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';

import { TestCaseBulkUploadDialog } from '@/features/admin/components/TestCaseBulkUploadDialog';
import { TestCaseFormDialog } from '@/features/admin/components/TestCaseFormDialog';
import {
  invalidateProblemTestCases,
  testCasesQueryKey,
} from '@/features/admin/hooks/test-case-queries';
import { useTestDataWrite } from '@/features/admin/hooks/use-test-data-write';

/**
 * A problem's test cases with their create, edit, bulk upload and delete
 * actions.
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

  const testCasesQuery = useQuery({
    queryKey: testCasesQueryKey(problemId),
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/problems/{id}/test-cases', {
        params: { path: { id: problemId } },
      });
      if (error) throw error;
      return data;
    },
  });

  function openForm(testCaseId?: number) {
    setEditingId(testCaseId);
    setFormOpen(true);
  }

  function confirmDelete(testCaseId: number) {
    confirm({
      title: t('admin.deleteConfirm'),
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

  return (
    <div className="space-y-3">
      <div className="flex justify-end gap-2">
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
          isEmpty={(testCases) => testCases.length === 0}
          empty={
            <div className="rounded-md border py-8 text-center text-sm text-muted-foreground">
              {t('admin.testCases.empty')}
            </div>
          }
        >
          {(testCases) => (
            <PaginatedList items={testCases} pageSize={20}>
              {(page) => (
                <div className="overflow-x-auto rounded-md border">
                  <table className="w-full text-sm">
                    <thead>
                      <tr className="border-b bg-muted/40">
                        <th className="px-3 py-2 text-left font-medium text-foreground/80 w-12">
                          {t('admin.testCases.field.position')}
                        </th>
                        <th className="px-3 py-2 text-left font-medium text-foreground/80 w-32">
                          {t('admin.testCases.field.label')}
                        </th>
                        <th className="px-3 py-2 text-left font-medium text-foreground/80">
                          {t('admin.testCases.field.input')}
                        </th>
                        <th className="px-3 py-2 text-left font-medium text-foreground/80">
                          {t('admin.testCases.field.expectedOutput')}
                        </th>
                        <th className="px-3 py-2 text-center font-medium text-foreground/80 w-20">
                          {t('admin.testCases.field.score')}
                        </th>
                        <th className="px-3 py-2 text-center font-medium text-foreground/80 w-20">
                          {t('admin.testCases.field.sample')}
                        </th>
                        <th className="px-3 py-2 w-20" />
                      </tr>
                    </thead>
                    <tbody>
                      {page.map((tc) => (
                        <tr
                          key={tc.id}
                          className="border-b last:border-0 hover:bg-muted/30"
                        >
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
                          <td className="px-3 py-2 text-center">{tc.score}</td>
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
              )}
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
