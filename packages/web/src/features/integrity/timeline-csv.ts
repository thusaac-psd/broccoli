import type { ScoreboardTable } from '@broccoli/web-sdk/contest';
import type { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  getVerdictBadge,
  type VerdictOutcome,
} from '@broccoli/web-sdk/submission';

import { entryTitle } from './display';
import {
  addressOf,
  type ApiEntry,
  contestOffset,
  type Device,
  deviceKey,
  sessionOf,
} from './timeline-model';

type T = ReturnType<typeof useTranslation>['t'];
type Lookup = ReturnType<typeof useTranslation>['lookup'];

/**
 * The timeline as a table for an appeal's record: one row per entry, the
 * time in UTC and from the contest's start, who, what, the outcome, the
 * address, the device and its client. `users` are the one or two people the
 * timeline shows, in the order their devices are numbered.
 */
export function timelineCsv(
  entries: readonly ApiEntry[],
  users: readonly { id: number; username: string }[],
  devices: readonly Device[],
  contest: { start: string } | null,
  t: T,
  lookup: Lookup,
): ScoreboardTable {
  const start = contest ? new Date(contest.start).getTime() : null;
  const deviceOf = new Map(
    devices.map((d) => [deviceKey(d.person, d.session_id ?? null), d]),
  );
  const rows = entries.map((entry) => {
    const person = entry.user_id === users[1]?.id ? 1 : 0;
    const device = deviceOf.get(deviceKey(person, sessionOf(entry)));
    const at = new Date(entry.at).getTime();
    // The verdict as the timeline shows it, in the reviewer's language.
    const outcome =
      entry.type === 'submission'
        ? getVerdictBadge(
            { verdict: entry.verdict, status: entry.status } as VerdictOutcome,
            { t, lookup },
          ).label
        : null;
    const what =
      entry.type === 'question'
        ? `${entryTitle(t, entry)} ${t('integrity.timeline.quoted', { text: entry.excerpt })}`
        : entryTitle(t, entry);
    const userAgent =
      entry.type === 'event' ? (entry.user_agent ?? null) : null;
    return [
      new Date(at).toISOString(),
      start === null ? null : contestOffset(at - start),
      users.find((u) => u.id === entry.user_id)?.username ?? null,
      what,
      outcome,
      addressOf(entry),
      device ? t('integrity.device.name', { number: device.number }) : null,
      userAgent ?? device?.user_agent ?? null,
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
