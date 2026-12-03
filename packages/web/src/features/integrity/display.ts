import type { useTranslation } from '@broccoli/web-sdk/i18n';

import type {
  ActivityFlag,
  ApiEntry,
  ClientSummary,
  Device,
  Person,
} from './timeline-model';

type T = ReturnType<typeof useTranslation>['t'];

export type FlagKind = ActivityFlag['kind'];

/** The colour of each of a person's devices, by device number. */
const DEVICE_TONES = [
  'bg-sky-500',
  'bg-amber-500',
  'bg-emerald-500',
  'bg-rose-500',
  'bg-violet-500',
  'bg-cyan-500',
  'bg-lime-500',
  'bg-fuchsia-500',
];

export function deviceTone(number: number): string {
  return DEVICE_TONES[(number - 1) % DEVICE_TONES.length];
}

/** The colour that tells the two people of a comparison apart. */
export const PERSON_TONES: Record<
  Person,
  { text: string; ring: string; bg: string; dot: string }
> = {
  0: {
    text: 'text-sky-700 dark:text-sky-300',
    ring: 'ring-sky-500/40',
    bg: 'bg-sky-500/10',
    dot: 'bg-sky-500',
  },
  1: {
    text: 'text-violet-700 dark:text-violet-300',
    ring: 'ring-violet-500/40',
    bg: 'bg-violet-500/10',
    dot: 'bg-violet-500',
  },
};

/** "Device 2", the name a device goes by on the page. */
export function deviceLabel(t: T, device: Device | undefined): string {
  return device
    ? t('integrity.device.name', { number: device.number })
    : t('integrity.device.unknown');
}

/** "Chrome 131 on Windows", "Broccoli CLI 0.1.0", or "Unknown client". */
export function clientText(t: T, client: ClientSummary): string {
  switch (client.kind) {
    case 'cli':
      return t('integrity.client.cli', { version: client.version ?? '' });
    case 'browser': {
      const browser = [client.name, client.version].filter(Boolean).join(' ');
      return client.os
        ? t('integrity.client.browserOn', { browser, os: client.os })
        : browser;
    }
    case 'unknown':
      return client.os
        ? t('integrity.client.unknownOn', { os: client.os })
        : t('integrity.client.unknown');
    default:
      return client.kind satisfies never;
  }
}

/** How loud a flag is: the first two are leads, the others context. */
export function flagTone(kind: FlagKind): string {
  switch (kind) {
    case 'concurrent_addresses':
    case 'shared_address':
      return 'text-amber-600 dark:text-amber-400';
    case 'failed_sign_ins':
    case 'session_revoked':
      return 'text-muted-foreground';
    default:
      return kind satisfies never;
  }
}

/** The short name of a kind of flag, for filters. */
export function flagLabel(t: T, kind: FlagKind): string {
  switch (kind) {
    case 'concurrent_addresses':
      return t('integrity.flag.concurrent.label');
    case 'shared_address':
      return t('integrity.flag.shared.label');
    case 'failed_sign_ins':
      return t('integrity.flag.failed.label');
    case 'session_revoked':
      return t('integrity.flag.revoked.label');
    default:
      return kind satisfies never;
  }
}

/** A key that tells a person's flags apart. */
export function flagKey(flag: ActivityFlag): string {
  switch (flag.kind) {
    case 'concurrent_addresses':
      return `${flag.kind}-${flag.from}`;
    case 'shared_address':
      return `${flag.kind}-${flag.address}`;
    case 'failed_sign_ins':
      return flag.kind;
    case 'session_revoked':
      return `${flag.kind}-${flag.at}`;
    default:
      return flag satisfies never;
  }
}

/** What an entry is, in one line: "Submitted A. Sum", "Signed in". */
export function entryTitle(t: T, entry: ApiEntry): string {
  switch (entry.type) {
    case 'submission':
      return t('integrity.timeline.submitted', {
        problem: entry.problem_label
          ? `${entry.problem_label}. ${entry.problem_title}`
          : entry.problem_title,
      });
    case 'question':
      return t('integrity.timeline.asked');
    case 'event':
      switch (entry.kind) {
        case 'signed_in':
          return entry.via === 'device'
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
          return entry.kind satisfies never;
      }
    default:
      return entry satisfies never;
  }
}
