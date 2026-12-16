import {
  type ApiClient,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import type { ContestSummary } from '@broccoli/web-sdk/contest';
import {
  isAlreadyDone,
  type ServerTableParams,
  useIdempotentRequest,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Checkbox,
  DataTable,
  type DataTableColumn,
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { toast } from 'sonner';

import { ARCHIVES_QUERY_KEY } from '@/features/archive/api/archives';
import { useCanReviewActivity } from '@/features/integrity/hooks';
import { toastUnsettled } from '@/lib/idempotency-feedback';

/** The most contests one archive holds (the server's `MAX_CONTESTS`). */
const MAX_CONTESTS = 50;

async function fetchContests(apiClient: ApiClient, params: ServerTableParams) {
  const { data, error } = await apiClient.GET('/contests', {
    params: {
      query: {
        page: params.page,
        per_page: params.per_page,
        search: params.search,
        sort_by: params.sort_by,
        sort_order: params.sort_order,
      },
    },
  });
  if (error) throw error;
  return { data: data.data, pagination: data.pagination };
}

function Check({
  checked,
  disabled,
  label,
  onChange,
}: {
  checked: boolean;
  disabled?: boolean;
  label: string;
  onChange: (checked: boolean) => void;
}) {
  return (
    <Checkbox
      aria-label={label}
      checked={checked}
      disabled={disabled}
      onCheckedChange={(next) => onChange(next === true)}
      className="align-middle"
    />
  );
}

export function NewArchiveDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const errorMessage = useErrorMessage();
  const queryClient = useQueryClient();
  const sendIdempotent = useIdempotentRequest();
  // In the order picked, which is the order the archive lists them.
  const [selected, setSelected] = useState<Map<number, string>>(
    () => new Map(),
  );
  const [pending, setPending] = useState(false);
  const canReviewActivity = useCanReviewActivity();
  const [includeActivity, setIncludeActivity] = useState(false);
  const full = selected.size >= MAX_CONTESTS;

  function toggle(contests: ContestSummary[], on: boolean) {
    setSelected((prev) => {
      const next = new Map(prev);
      for (const contest of contests) {
        if (!on) next.delete(contest.id);
        else if (next.size < MAX_CONTESTS) next.set(contest.id, contest.title);
      }
      return next;
    });
  }

  const columns: DataTableColumn<ContestSummary>[] = [
    {
      id: 'select',
      size: 40,
      header: ({ table }) => {
        const rows = table.getRowModel().rows.map((row) => row.original);
        const all = rows.length > 0 && rows.every((c) => selected.has(c.id));
        return (
          <Check
            label={t('archives.dialog.selectPage')}
            checked={all}
            disabled={rows.length === 0 || (full && !all)}
            onChange={(on) => toggle(rows, on)}
          />
        );
      },
      cell: ({ row }) => {
        const checked = selected.has(row.original.id);
        return (
          <Check
            label={t('archives.dialog.select', { title: row.original.title })}
            checked={checked}
            disabled={full && !checked}
            onChange={(on) => toggle([row.original], on)}
          />
        );
      },
    },
    {
      accessorKey: 'title',
      header: t('archives.column.contests'),
      cell: ({ row }) => (
        <span className="font-medium">{row.original.title}</span>
      ),
    },
    {
      accessorKey: 'start_time',
      header: t('archives.dialog.starts'),
      sortKey: 'start_time',
      size: 180,
      cell: ({ row }) => (
        <span className="text-muted-foreground">
          <Timestamp value={row.original.start_time} />
        </span>
      ),
    },
  ];

  async function start() {
    const body = {
      contest_ids: [...selected.keys()],
      include_activity: canReviewActivity && includeActivity,
    };
    setPending(true);
    const { error } = await sendIdempotent(body, (key) =>
      apiClient.POST('/archives', {
        headers: { 'Idempotency-Key': key },
        body,
      }),
    );
    setPending(false);
    const refetch = () =>
      queryClient.invalidateQueries({ queryKey: ARCHIVES_QUERY_KEY });
    if (toastUnsettled(error, t, { refetch })) return;
    if (error && !isAlreadyDone(error)) {
      toast.error(errorMessage(error, t('archives.createError')));
      return;
    }
    toast.success(t('archives.queued'));
    refetch();
    setSelected(new Map());
    setIncludeActivity(false);
    onOpenChange(false);
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-3xl max-h-[90vh] flex flex-col">
        <DialogHeader>
          <DialogTitle>{t('archives.dialog.title')}</DialogTitle>
        </DialogHeader>
        <div className="min-h-0 flex-1 overflow-y-auto">
          <DataTable
            columns={columns}
            queryKey={['archive-contest-picker']}
            fetchFn={fetchContests}
            searchable
            searchPlaceholder={t('archives.dialog.search')}
            defaultPerPage={10}
            defaultSortBy="start_time"
            defaultSortOrder="desc"
            emptyMessage={t('admin.noContests')}
          />
        </div>
        {canReviewActivity && (
          <label className="flex items-start gap-2 text-sm">
            <Checkbox
              checked={includeActivity}
              onCheckedChange={(next) => setIncludeActivity(next === true)}
              className="mt-0.5"
            />
            <span>
              {t('archives.dialog.includeActivity')}
              <span className="block text-xs text-muted-foreground">
                {t('archives.dialog.includeActivityHint')}
              </span>
            </span>
          </label>
        )}
        <DialogFooter className="items-center gap-2 sm:justify-between">
          <div className="flex items-center gap-2 text-sm text-muted-foreground tabular-nums">
            {t('archives.dialog.selected', { count: selected.size })}
            {selected.size > 0 && (
              <Button
                variant="link"
                size="sm"
                className="h-auto p-0"
                onClick={() => setSelected(new Map())}
              >
                {t('archives.dialog.clear')}
              </Button>
            )}
          </div>
          <Button disabled={pending || selected.size === 0} onClick={start}>
            {t('archives.dialog.start')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
