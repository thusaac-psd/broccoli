import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import {
  Button,
  Label,
  QueryView,
  Switch,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { Download } from 'lucide-react';
import { useId, useState } from 'react';

import type { BoardFeed, Shot } from '../feed/types.ts';
import { useStudioApi } from './api.ts';
import { useNoteText } from './AutoCut.tsx';
import { type CsvWords, logCsv } from './log-csv.ts';
import { shotDetail } from './shot-detail.ts';

/** How many moves the log shows. */
const LOG_LIMIT = 50;
const LOG_POLL_MS = 10_000;

/** Names slates in the log, as the console lists them. */
type Slates = readonly { id: number; name: string }[] | null;

/** What a logged move put up: its scene, and the team, problem, person or
    slate it shows. */
function useShotText(board: BoardFeed | null, slates: Slates) {
  const { t } = useTranslation();
  return (shot: Shot): string =>
    [
      t(`studio.console.scenes.${shot.scene}`, { defaultValue: shot.scene }),
      shotDetail(shot, board, slates),
    ]
      .filter(Boolean)
      .join(' · ');
}

/**
 * The show's last moves, newest first: who put what on air, and when. Edits
 * of Preview are left out until asked for: a minute's typing would fill the
 * list.
 */
export function ShowLog({
  contestId,
  version,
  board,
  slates,
}: {
  contestId: number;
  /** The show's version, so a move re-reads the log at once. */
  version: number;
  /** Names the teams in the shots and in Auto's reasons. */
  board: BoardFeed | null;
  slates: Slates;
}) {
  const { t } = useTranslation();
  const id = useId();
  const studio = useStudioApi(contestId);
  const noteText = useNoteText(board);
  const shotText = useShotText(board, slates);
  const [previews, setPreviews] = useState(false);
  const query = useLiveQuery({
    queryKey: [
      'studio',
      String(contestId),
      'log',
      String(version),
      String(previews),
    ],
    queryFn: () => studio.log(LOG_LIMIT, previews),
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
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <ExportLog contestId={contestId} board={board} slates={slates} />
        <span className="flex items-center gap-2">
          <Switch
            id={id}
            checked={previews}
            onCheckedChange={setPreviews}
            data-testid="log-previews"
          />
          <Label htmlFor={id} className="text-sm font-normal">
            {t('studio.console.log.showPreviews')}
          </Label>
        </span>
      </div>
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
          <ul className="divide-y rounded-md border" data-testid="show-log">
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
                      ? shotText(entry.shot)
                      : null}
                </span>
                <span className="max-w-24 shrink-0 truncate text-xs text-muted-foreground">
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
  slates,
}: {
  contestId: number;
  board: BoardFeed | null;
  slates: Slates;
}) {
  const { t } = useTranslation();
  const studio = useStudioApi(contestId);
  const noteText = useNoteText(board);
  const shotText = useShotText(board, slates);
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
      move.note ? noteText(move.note) : move.shot ? shotText(move.shot) : '',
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
