import type { ScoreboardTable } from '@broccoli/web-sdk/contest';
import type { useTranslation } from '@broccoli/web-sdk/i18n';

import {
  addressOf,
  type ContestantActivity,
  contestOffset,
  type Device,
  sessionOf,
  type TimelineEntry,
} from './timeline-model';

type T = ReturnType<typeof useTranslation>['t'];

function what(entry: Exclude<TimelineEntry, { type: 'marker' }>, t: T): string {
  switch (entry.type) {
    case 'submission': {
      const s = entry.submission;
      const problem = s.problem_label
        ? `${s.problem_label}. ${s.problem_title}`
        : s.problem_title;
      return t('integrity.timeline.submitted', { problem });
    }
    case 'question':
      return `${t('integrity.timeline.asked')} ${t('integrity.timeline.quoted', { text: entry.question.excerpt })}`;
    case 'event':
      switch (entry.event.kind) {
        case 'signed_in':
          return entry.event.via === 'device'
            ? t('integrity.timeline.signedInDevice')
            : t('integrity.timeline.signedInPassword');
        case 'sign_in_failed':
          return t('integrity.timeline.signInFailed');
        case 'signed_out':
          return t('integrity.timeline.signedOut');
        case 'session_revoked':
          return t('integrity.timeline.revoked');
        case 'address_changed':
          return t('integrity.timeline.addressChanged');
        default:
          return entry.event.kind satisfies never;
      }
    default:
      return entry satisfies never;
  }
}

/**
 * The timeline as a table for an appeal's record: one row per entry, the
 * time in UTC and from the contest's start, who, what, the outcome, the
 * address, the device and its client.
 */
export function timelineCsv(
  entries: readonly TimelineEntry[],
  people: readonly ContestantActivity[],
  devices: readonly Device[],
  contest: { start: string } | null,
  t: T,
): ScoreboardTable {
  const start = contest ? new Date(contest.start).getTime() : null;
  const deviceOf = new Map(
    devices.map((d) => [`${d.person}:${d.sessionId}`, d]),
  );
  const rows = entries.flatMap((entry) => {
    if (entry.type === 'marker') return [];
    const device = deviceOf.get(`${entry.person}:${sessionOf(entry)}`);
    const user = people[entry.person]?.user;
    const outcome =
      entry.type === 'submission'
        ? (entry.submission.verdict ?? entry.submission.status)
        : null;
    const userAgent =
      entry.type === 'event' ? (entry.event.user_agent ?? null) : null;
    return [
      [
        new Date(entry.at).toISOString(),
        start === null ? null : contestOffset(entry.at - start),
        user?.username ?? null,
        what(entry, t),
        outcome,
        addressOf(entry),
        device ? t('integrity.device.name', { number: device.number }) : null,
        userAgent ?? device?.userAgent ?? null,
      ],
    ];
  });
  return {
    columns: [
      t('integrity.csv.timeUtc'),
      t('integrity.csv.offset'),
      t('integrity.csv.username'),
      t('integrity.csv.what'),
      t('integrity.csv.outcome'),
      t('integrity.csv.address'),
      t('integrity.csv.device'),
      t('integrity.csv.client'),
    ],
    rows,
  };
}
