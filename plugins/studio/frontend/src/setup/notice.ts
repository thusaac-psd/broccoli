import type { RecordingMode } from '../feed/types.ts';
import { REPLAY_KEEP_MINUTES } from './recording.ts';

/**
 * The translation key of the line contestants are told, or null when no
 * machine captures: nothing is shown or recorded then, whatever the setting
 * says. Recording says what it records
 * and for how many days (`{days}`), or for replays, the minutes
 * (`{minutes}`); capture alone says the feeds go to the broadcast and are
 * not kept.
 */
export function noticeKey(notice: {
  capture: boolean;
  mode: RecordingMode;
}):
  | 'studio.notice.both'
  | 'studio.notice.replays'
  | 'studio.notice.webcams'
  | 'studio.notice.screens'
  | 'studio.notice.live'
  | null {
  if (!notice.capture) return null;
  switch (notice.mode) {
    case 'both':
      return 'studio.notice.both';
    case 'replays':
      return 'studio.notice.replays';
    case 'webcams':
      return 'studio.notice.webcams';
    case 'screens':
      return 'studio.notice.screens';
    case 'off':
      return 'studio.notice.live';
    default:
      return notice.mode satisfies never;
  }
}

/**
 * The line contestants are told, or '' when there is none: the recording
 * line, followed, when the machines count how much each screen changes,
 * by the sentence that says so.
 */
export function noticeText(
  t: (key: string, params?: Record<string, string | number>) => string,
  notice: {
    capture: boolean;
    mode: RecordingMode;
    retention_days: number;
    activity: boolean;
  },
): string {
  const key = noticeKey(notice);
  if (!key) return '';
  const text = t(key, {
    days: notice.retention_days,
    minutes: REPLAY_KEEP_MINUTES,
  });
  return notice.activity
    ? t('studio.notice.withActivity', { notice: text })
    : text;
}
