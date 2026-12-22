import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { Button, QueryView, Timestamp } from '@broccoli/web-sdk/ui';
import { Download } from 'lucide-react';
import { useState } from 'react';

import type { BoardFeed } from '../feed/types.ts';
import { useStudioApi } from './api.ts';
import { useNoteText } from './AutoCut.tsx';
import { type CsvWords, logCsv } from './log-csv.ts';

/** How many moves the log shows. */
const LOG_LIMIT = 50;
const LOG_POLL_MS = 10_000;

/** The show's last moves, newest first: who put what on air, and when. */
export function ShowLog({
  contestId,
  version,
  board,
}: {
  contestId: number;
  /** The show's version, so a move re-reads the log at once. */
  version: number;
  /** Names the teams in Auto's reasons. */
  board: BoardFeed | null;
}) {
  const { t } = useTranslation();
  const studio = useStudioApi(contestId);
  const noteText = useNoteText(board);
  const query = useLiveQuery({
    queryKey: ['studio', String(contestId), 'log', String(version)],
    queryFn: () => studio.log(LOG_LIMIT),
    pace: LOG_POLL_MS,
    // Every move the log lists is announced as it is made, on air or in
    // preview, by this console or another.
    live: {
      channel: contestChannel(contestId),
      topics: ['studio.show', 'studio.preview'],
      invalidates: ['studio', String(contestId), 'log'],
      spreadMs: 0,
    },
    placeholderData: (previous) => previous,
  });
  return (
    <div className="flex flex-col gap-2">
      <ExportLog contestId={contestId} board={board} />
      <QueryView
        query={query}
        isEmpty={(data) => data.entries.length === 0}
        empty={
          <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
            {t('studio.console.log.none')}
          </p>
        }
      >
        {(data) => (
          <ul className="max-h-80 divide-y overflow-y-auto rounded-md border">
            {data.entries.map((entry) => (
              <li
                key={entry.id}
                className="flex items-center gap-2 px-3 py-1.5 text-sm"
              >
                <span className="w-20 shrink-0 truncate font-medium">
                  {t(`studio.console.log.${entry.action}`, {
                    defaultValue: entry.action,
                  })}
                </span>
                <span className="min-w-0 flex-1 truncate text-muted-foreground">
                  {entry.note
                    ? noteText(entry.note)
                    : entry.shot
                      ? t(`studio.console.scenes.${entry.shot.scene}`, {
                          defaultValue: entry.shot.scene,
                        })
                      : null}
                </span>
                <span className="truncate text-xs text-muted-foreground">
                  {entry.by}
                </span>
                <Timestamp
                  value={entry.at_ms}
                  format="time"
                  className="shrink-0 text-xs text-muted-foreground"
                />
              </li>
            ))}
          </ul>
        )}
      </QueryView>
    </div>
  );
}

/** Downloads the whole log, moves and openings of recordings, as CSV. */
function ExportLog({
  contestId,
  board,
}: {
  contestId: number;
  board: BoardFeed | null;
}) {
  const { t } = useTranslation();
  const studio = useStudioApi(contestId);
  const noteText = useNoteText(board);
  const errorMessage = useErrorMessage();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const words: CsvWords = {
    header: [
      t('studio.console.log.csv.time'),
      t('studio.console.log.csv.kind'),
      t('studio.console.log.csv.action'),
      t('studio.console.log.csv.what'),
      t('studio.console.log.csv.team'),
      t('studio.console.log.csv.by'),
    ],
    move: t('studio.console.log.csv.move'),
    playback: t('studio.console.log.csv.playback'),
    opened: t('studio.console.log.csv.opened'),
    action: (action) =>
      t(`studio.console.log.${action}`, { defaultValue: action }),
    what: (move) =>
      move.note
        ? noteText(move.note)
        : move.shot
          ? t(`studio.console.scenes.${move.shot.scene}`, {
              defaultValue: move.shot.scene,
            })
          : '',
  };
  const download = async () => {
    setBusy(true);
    setSaid(null);
    try {
      const data = await studio.logExport();
      const blob = new Blob([logCsv(data, words)], {
        type: 'text/csv;charset=utf-8',
      });
      const link = document.createElement('a');
      link.href = URL.createObjectURL(blob);
      link.download = `studio-log-contest-${contestId}.csv`;
      link.click();
      // Revoked once the browser has long started the download, never before.
      window.setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
      if (data.truncated) setSaid(t('studio.console.log.exportTruncated'));
    } catch (error) {
      setSaid(errorMessage(error, t('studio.console.log.exportFailed')));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Button
        variant="outline"
        size="sm"
        disabled={busy}
        onClick={() => void download()}
        data-testid="log-export"
      >
        <Download className="size-4" aria-hidden />
        {busy
          ? t('studio.console.log.exporting')
          : t('studio.console.log.export')}
      </Button>
      {said ? (
        <span
          className="text-xs text-muted-foreground"
          data-testid="log-export-said"
        >
          {said}
        </span>
      ) : null}
    </div>
  );
}
