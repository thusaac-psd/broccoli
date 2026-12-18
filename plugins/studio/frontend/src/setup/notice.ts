import type { RecordingMode } from '../feed/types.ts';

/**
 * The translation key of the line contestants are told, or null when the
 * contest neither captures nor records. Recording says what it records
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
      return notice.capture ? 'studio.notice.live' : null;
    default:
      return notice.mode satisfies never;
  }
}
