import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  toast,
} from '@broccoli/web-sdk/ui';
import { saveCsv } from '@broccoli/web-sdk/utils';
import { Download } from 'lucide-react';
import { useState } from 'react';

import { useSimilarityApi } from '../api';
import { habitsCsvHeader, habitsCsvRow } from '../lib/csv';
import type { FlaggedHabits, HabitFilters } from '../types';

/** Rows asked for at a time: the most the list serves in one page. */
const PAGE = 200;

/**
 * Downloads the AI signals list as CSV: the rows under the table's filters
 * and search, the selected ones, or all of them.
 */
export function HabitsExport({
  contestId,
  filters,
  search,
  selected,
  rowKey,
}: {
  contestId: number;
  filters: HabitFilters;
  search: string;
  selected: ReadonlySet<string>;
  rowKey: (row: FlaggedHabits) => string;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useSimilarityApi(contestId);
  const [busy, setBusy] = useState(false);

  const download = async (scope: 'filtered' | 'selected' | 'all') => {
    setBusy(true);
    try {
      const context = {
        contestId,
        threshold: 0,
        origin: window.location.origin,
      };
      const parts: BlobPart[] = [habitsCsvHeader];
      for (let page = 1, pages = 1; page <= pages; page++) {
        const result = await api.habits(scope === 'filtered' ? filters : {}, {
          page,
          per_page: PAGE,
          search: scope === 'filtered' ? search : undefined,
        });
        pages = result.pagination.total_pages;
        const rows =
          scope === 'selected'
            ? result.data.filter((row) => selected.has(rowKey(row)))
            : result.data;
        parts.push(new Blob(rows.map((row) => habitsCsvRow(row, context))));
      }
      saveCsv(parts, `dolos-${contestId}-ai-signals.csv`);
    } catch (error) {
      toast.error(errorMessage(error, t('dolos.export.failed')));
    } finally {
      setBusy(false);
    }
  };

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="outline"
          size="sm"
          disabled={busy}
          className="h-9 gap-1.5"
        >
          <Download className="h-4 w-4" />
          {t(busy ? 'dolos.export.busy' : 'dolos.export.button')}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuItem onSelect={() => void download('filtered')}>
          {t('dolos.export.filtered')}
        </DropdownMenuItem>
        <DropdownMenuItem
          disabled={selected.size === 0}
          onSelect={() => void download('selected')}
        >
          {t('dolos.export.selected', { count: selected.size })}
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => void download('all')}>
          {t('dolos.export.all')}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
