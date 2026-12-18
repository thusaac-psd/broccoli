import { usePluginApi } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { Video, X } from 'lucide-react';
import { useState } from 'react';

import type { RecordingNotice as Notice } from '../feed/types.ts';
import { noticeKey } from './notice.ts';
import { REPLAY_KEEP_MINUTES } from './recording.ts';

/** How often the notice is read again: staff change it before a contest. */
const NOTICE_STALE_MS = 60_000;

const dismissedKey = (contestId: number) =>
  `studio.notice.dismissed.${contestId}`;

const dismissedText = (contestId: number) => {
  try {
    return window.localStorage.getItem(dismissedKey(contestId));
  } catch {
    return null;
  }
};

/**
 * A line atop the contest's pages that tells whoever takes part that their
 * machine's webcam and screen go to the broadcast, and what is recorded and
 * for how long. It closes until what it says changes. A contest that
 * neither captures nor records shows nothing, and so does every page for
 * staff and anyone not registered: staff read it on the Recording tab.
 */
export function RecordingNotice({ contestId }: { contestId?: number }) {
  const { user } = useAuth();
  if (contestId === undefined || !user) return null;
  return <NoticeLine contestId={contestId} />;
}

function NoticeLine({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const api = usePluginApi('studio');
  const query = useQuery({
    queryKey: ['studio', String(contestId), 'recording-notice'],
    queryFn: () =>
      api.get<Notice | null>(
        `/api/plugins/studio/contests/${contestId}/recording/notice`,
      ),
    staleTime: NOTICE_STALE_MS,
  });
  const state = useQueryState(query);
  const [dismissed, setDismissed] = useState(() => dismissedText(contestId));
  // The line adds to the page; a page whose notice cannot be read still
  // shows its own content and its own failures, so nothing shows here.
  if (state.status !== 'data' || state.data === null) return null;
  const key = noticeKey(state.data);
  if (!key) return null;
  const text = t(key, {
    days: state.data.retention_days,
    minutes: REPLAY_KEEP_MINUTES,
  });
  if (dismissed === text) return null;
  const dismiss = () => {
    try {
      window.localStorage.setItem(dismissedKey(contestId), text);
    } catch {
      // A browser that keeps nothing shows the line again next time.
    }
    setDismissed(text);
  };
  return (
    <div
      className="flex items-center gap-2 border-b bg-muted/50 px-3 py-1.5 text-sm"
      role="note"
      data-testid="recording-notice-line"
    >
      <Video className="size-4 shrink-0 text-muted-foreground" aria-hidden />
      <p className="min-w-0 flex-1">{text}</p>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="size-7 shrink-0"
        aria-label={t('studio.notice.close')}
        onClick={dismiss}
      >
        <X />
      </Button>
    </div>
  );
}
