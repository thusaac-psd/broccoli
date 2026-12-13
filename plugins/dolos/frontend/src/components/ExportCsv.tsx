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
import { Download } from 'lucide-react';
import { useState } from 'react';

import { useSimilarityApi } from '../api';
import { csvHeader, csvRow, type ExportKind } from '../lib/csv';
import { settled } from '../lib/settle';

export function ExportCsv({
  contestId,
  kind,
  query,
  selected,
}: {
  contestId: number;
  kind: ExportKind;
  query: string;
  selected: ReadonlySet<number>;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useSimilarityApi(contestId);
  const [busy, setBusy] = useState(false);

  const download = async (scope: 'filtered' | 'selected' | 'all') => {
    setBusy(true);
    try {
      const result = await settled(
        api.createExport(
          kind,
          scope === 'filtered' ? query : '',
          scope === 'selected' ? [...selected] : undefined,
        ),
        t,
      );
      if (!result) throw new Error(t('dolos.export.failed'));
      const { id, pages, threshold } = result.data;
      const context = { contestId, threshold, origin: window.location.origin };
      const parts: BlobPart[] = [csvHeader(kind)];
      for (let page = 1; page <= pages; page++) {
        const rows = await api.exportPage(id, page);
        parts.push(new Blob(rows.map((row) => csvRow(row, context))));
      }

      const url = URL.createObjectURL(
        new Blob(parts, { type: 'text/csv;charset=utf-8' }),
      );
      try {
        const link = document.createElement('a');
        link.href = url;
        link.download = `dolos-${contestId}-${kind === 'pairs' ? 'code-similarity' : 'ai-matches'}.csv`;
        link.click();
      } finally {
        URL.revokeObjectURL(url);
      }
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
