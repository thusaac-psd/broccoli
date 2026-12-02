import {
  parseApiError,
  useApiBasePath,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Badge,
  Button,
  DataTable,
  type DataTableColumn,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Timestamp,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { formatBytes } from '@broccoli/web-sdk/utils';
import { useQueryClient } from '@tanstack/react-query';
import { Download, Plus, Trash2, TriangleAlert } from 'lucide-react';
import { useCallback, useState } from 'react';
import { toast } from 'sonner';

import {
  type Archive,
  ARCHIVES_QUERY_KEY,
  downloadArchive,
  fetchArchives,
} from '@/features/archive/api/archives';
import { NewArchiveDialog } from '@/features/archive/components/NewArchiveDialog';

/** How many contest titles a row names before "+N more". */
const SHOWN_CONTESTS = 2;

function ContestsCell({ archive }: { archive: Archive }) {
  const { t } = useTranslation();
  const shown = archive.contests.slice(0, SHOWN_CONTESTS);
  const more = archive.contests.length - shown.length;
  return (
    <div className="min-w-32">
      {shown.map((contest) => (
        <div key={contest.id} className="truncate font-medium">
          {contest.title ?? `#${contest.id}`}
        </div>
      ))}
      {more > 0 && (
        <div className="text-xs text-muted-foreground">
          {t('archives.moreContests', { count: more })}
        </div>
      )}
      <div className="mt-1 text-xs text-muted-foreground">
        <Timestamp value={archive.created_at} />
        {archive.requested_by &&
          ` · ${archive.requested_by.display_name || archive.requested_by.username}`}
      </div>
    </div>
  );
}

function StatusCell({ archive }: { archive: Archive }) {
  const { t } = useTranslation();
  const { status, progress, warnings, error } = archive;
  if (status === 'queued' || status === 'running') {
    const percent =
      progress.total > 0
        ? Math.min(99, Math.floor((progress.done / progress.total) * 100))
        : null;
    return (
      <span className="text-muted-foreground tabular-nums">
        {t(`archives.status.${status}`)}
        {status === 'running' && percent !== null && ` · ${percent}%`}
      </span>
    );
  }
  if (status === 'failed') {
    return (
      <div className="max-w-64">
        <Badge variant="destructive">{t('archives.status.failed')}</Badge>
        {error && (
          <p className="mt-1 text-xs text-muted-foreground break-words">
            {t(`archives.error.${error}`)}
          </p>
        )}
      </div>
    );
  }
  return (
    <div className="flex flex-wrap items-center gap-x-2">
      <span>{t('archives.status.done')}</span>
      {archive.size_bytes != null && (
        <span className="tabular-nums text-xs text-muted-foreground">
          {formatBytes(archive.size_bytes)}
        </span>
      )}
      {warnings.length > 0 && (
        <Popover>
          <PopoverTrigger asChild>
            <button
              type="button"
              className="inline-flex items-center gap-1 text-xs text-amber-700 dark:text-amber-400"
            >
              <TriangleAlert className="h-3.5 w-3.5" />
              {t('archives.warnings', { count: warnings.length })}
            </button>
          </PopoverTrigger>
          <PopoverContent className="w-80 text-sm">
            <ul className="list-disc space-y-1 ps-4">
              {warnings.map((warning) => (
                <li key={`${warning.code}:${JSON.stringify(warning.params)}`}>
                  {t(`archives.warning.${warning.code}`, warning.params)}
                </li>
              ))}
            </ul>
          </PopoverContent>
        </Popover>
      )}
    </div>
  );
}

function useColumns({
  onDownload,
  onDelete,
}: {
  onDownload: (archive: Archive) => void;
  onDelete: (archive: Archive) => void;
}): DataTableColumn<Archive>[] {
  const { t } = useTranslation();
  return [
    {
      id: 'contests',
      header: t('archives.column.contests'),
      cell: ({ row }) => <ContestsCell archive={row.original} />,
    },
    {
      id: 'status',
      header: t('archives.column.status'),
      cell: ({ row }) => <StatusCell archive={row.original} />,
    },
    {
      id: 'actions',
      header: '',
      size: 96,
      cell: ({ row }) => (
        <div className="flex items-center justify-end gap-1">
          {row.original.status === 'done' && (
            <Button
              size="sm"
              variant="outline"
              className="h-8"
              aria-label={t('archives.download')}
              onClick={() => onDownload(row.original)}
            >
              <Download className="h-3.5 w-3.5 sm:mr-1" />
              <span className="hidden sm:inline">{t('archives.download')}</span>
            </Button>
          )}
          <Button
            size="icon"
            variant="ghost"
            className="h-8 w-8"
            aria-label={t('archives.delete')}
            onClick={() => onDelete(row.original)}
          >
            <Trash2 className="h-3.5 w-3.5" />
          </Button>
        </div>
      ),
    },
  ];
}

export function ArchivesTable() {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const apiBasePath = useApiBasePath();
  const errorMessage = useErrorMessage();
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  const [creating, setCreating] = useState(false);
  // Poll only while an export is queued or running.
  const [active, setActive] = useState(false);
  const fetchPage = useCallback(
    async (...args: Parameters<typeof fetchArchives>) => {
      const page = await fetchArchives(...args);
      setActive(
        page.data.some((a) => a.status === 'queued' || a.status === 'running'),
      );
      return page;
    },
    [],
  );

  async function handleDownload(archive: Archive) {
    try {
      await downloadArchive(apiClient, apiBasePath, archive.id);
    } catch (error) {
      toast.error(errorMessage(error, t('archives.downloadError')));
      queryClient.invalidateQueries({ queryKey: ARCHIVES_QUERY_KEY });
    }
  }

  function handleDelete(archive: Archive) {
    const unfinished =
      archive.status === 'queued' || archive.status === 'running';
    confirm({
      title: t('archives.deleteTitle'),
      description: unfinished
        ? t('archives.deleteRunningBody')
        : t('archives.deleteBody'),
      confirmLabel: t('archives.delete'),
      destructive: true,
      failureMessage: t('archives.deleteError'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE('/archives/{id}', {
          params: { path: { id: archive.id } },
        });
        // Already gone is what was asked for.
        if (error && parseApiError(error)?.code !== 'NOT_FOUND') {
          throw error;
        }
        toast.success(t('archives.deleted'));
        queryClient.invalidateQueries({ queryKey: ARCHIVES_QUERY_KEY });
      },
    });
  }

  const columns = useColumns({
    onDownload: handleDownload,
    onDelete: handleDelete,
  });

  return (
    <>
      <DataTable
        columns={columns}
        queryKey={ARCHIVES_QUERY_KEY}
        fetchFn={fetchPage}
        defaultPerPage={20}
        emptyMessage={t('archives.empty')}
        pollEveryMs={active ? 3000 : undefined}
        toolbar={
          <Button
            size="sm"
            className="ml-auto"
            onClick={() => setCreating(true)}
          >
            <Plus className="h-4 w-4 mr-1" />
            {t('archives.new')}
          </Button>
        }
      />
      <NewArchiveDialog open={creating} onOpenChange={setCreating} />
      {confirmDialog}
    </>
  );
}
