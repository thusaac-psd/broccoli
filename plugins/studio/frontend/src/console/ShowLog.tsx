import { useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { QueryView, Timestamp } from '@broccoli/web-sdk/ui';

import { useStudioApi } from './api.ts';
import { useNoteText } from './AutoCut.tsx';

/** How many moves the log shows. */
const LOG_LIMIT = 50;
const LOG_POLL_MS = 10_000;

/** The show's last moves, newest first: who put what on air, and when. */
export function ShowLog({
  contestId,
  version,
}: {
  contestId: number;
  /** The show's version, so a move re-reads the log at once. */
  version: number;
}) {
  const { t } = useTranslation();
  const studio = useStudioApi(contestId);
  const noteText = useNoteText();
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
  );
}
