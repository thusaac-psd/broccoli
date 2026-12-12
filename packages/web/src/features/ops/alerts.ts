import { DLQ_MANAGE, PLUGIN_MANAGE } from '@broccoli/web-sdk/permissions';

import type { MessageKey } from '@/lib/i18n/catalog';

import type { AlertKind, OpsAlert } from '../system/types';

export type OpsTab =
  | 'queue'
  | 'issues'
  | 'errors'
  | 'workers'
  | 'logs'
  | 'infra';

/** Where an alert's action takes its admin. */
export type AlertAction =
  | { tab: OpsTab; label: MessageKey }
  /** A page of its own, shown only to who holds `permission`. */
  | { to: string; label: MessageKey; permission: string };

/** The words and the next step of each alert kind. */
export function alertPresentation(kind: AlertKind): {
  title: MessageKey;
  hint: MessageKey;
  action?: AlertAction;
} {
  const workers = { tab: 'workers', label: 'ops.action.viewWorkers' } as const;
  const infra = { tab: 'infra', label: 'ops.action.viewInfra' } as const;
  switch (kind) {
    case 'queue_unreachable':
      return {
        title: 'ops.alert.queue_unreachable.title',
        hint: 'ops.alert.queue_unreachable.hint',
        action: infra,
      };
    case 'no_workers':
      return {
        title: 'ops.alert.no_workers.title',
        hint: 'ops.alert.no_workers.hint',
        action: workers,
      };
    case 'none_accepting':
      return {
        title: 'ops.alert.none_accepting.title',
        hint: 'ops.alert.none_accepting.hint',
        action: workers,
      };
    case 'workers_offline':
      return {
        title: 'ops.alert.workers_offline.title',
        hint: 'ops.alert.workers_offline.hint',
        action: workers,
      };
    case 'incompatible_workers':
      return {
        title: 'ops.alert.incompatible_workers.title',
        hint: 'ops.alert.incompatible_workers.hint',
        action: workers,
      };
    case 'verdicts_slow':
      return {
        title: 'ops.alert.verdicts_slow.title',
        hint: 'ops.alert.verdicts_slow.hint',
        action: workers,
      };
    case 'oldest_waiting':
      return {
        title: 'ops.alert.oldest_waiting.title',
        hint: 'ops.alert.oldest_waiting.hint',
        action: { tab: 'queue', label: 'ops.action.viewQueue' },
      };
    case 'falling_behind':
      return {
        title: 'ops.alert.falling_behind.title',
        hint: 'ops.alert.falling_behind.hint',
        action: workers,
      };
    case 'system_errors':
      return {
        title: 'ops.alert.system_errors.title',
        hint: 'ops.alert.system_errors.hint',
        action: { tab: 'errors', label: 'ops.action.viewErrors' },
      };
    case 'submissions_parked':
      return {
        title: 'ops.alert.submissions_parked.title',
        hint: 'ops.alert.submissions_parked.hint',
        action: {
          to: '/admin/plugins',
          label: 'ops.action.openPlugins',
          permission: PLUGIN_MANAGE,
        },
      };
    case 'dead_letters':
      return {
        title: 'ops.alert.dead_letters.title',
        hint: 'ops.alert.dead_letters.hint',
        action: {
          to: '/admin/dlq',
          label: 'ops.action.openDlq',
          permission: DLQ_MANAGE,
        },
      };
    case 'servers_not_ready':
      return {
        title: 'ops.alert.servers_not_ready.title',
        hint: 'ops.alert.servers_not_ready.hint',
        action: infra,
      };
    case 'servers_mixed':
      return {
        title: 'ops.alert.servers_mixed.title',
        hint: 'ops.alert.servers_mixed.hint',
        action: infra,
      };
    case 'contestants_disconnected':
      return {
        title: 'ops.alert.contestants_disconnected.title',
        hint: 'ops.alert.contestants_disconnected.hint',
        action: { tab: 'issues', label: 'ops.action.viewIssues' },
      };
    case 'technical_reports':
      return {
        title: 'ops.alert.technical_reports.title',
        hint: 'ops.alert.technical_reports.hint',
        action: { tab: 'issues', label: 'ops.action.viewReports' },
      };
    default:
      return kind satisfies never;
  }
}

/** One alert's identity for "is it new": its kind at its severity. */
export function alertKey(alert: OpsAlert): string {
  return `${alert.kind}:${alert.severity}`;
}

/**
 * The alerts in `now` that were not in `before` (by `alertKey`): what a
 * notification announces. An alert that escalates to critical is new.
 */
export function newAlerts(
  before: ReadonlySet<string>,
  now: readonly OpsAlert[],
): OpsAlert[] {
  return now.filter((a) => !before.has(alertKey(a)));
}

/** Seconds as the duration parts the `ops.duration.*` messages take. */
export function durationParts(
  totalSeconds: number,
):
  | { key: 'ops.duration.seconds'; seconds: number }
  | { key: 'ops.duration.minutes'; minutes: number; seconds: number }
  | { key: 'ops.duration.hours'; hours: number; minutes: number } {
  const s = Math.max(0, Math.round(totalSeconds));
  if (s < 60) return { key: 'ops.duration.seconds', seconds: s };
  if (s < 3600) {
    return {
      key: 'ops.duration.minutes',
      minutes: Math.floor(s / 60),
      seconds: s % 60,
    };
  }
  return {
    key: 'ops.duration.hours',
    hours: Math.floor(s / 3600),
    minutes: Math.floor((s % 3600) / 60),
  };
}
