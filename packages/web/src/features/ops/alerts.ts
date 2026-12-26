import {
  CONTEST_MANAGE,
  DLQ_MANAGE,
  PLUGIN_MANAGE,
  SYSTEM_VIEW,
} from '@broccoli/web-sdk/permissions';

import type { MessageKey } from '@/lib/i18n/catalog';

import type { AlertKind, OpsAlert } from '../system/types';
import { issuesHref } from './ops-links.ts';

export type OpsTab =
  | 'queue'
  | 'issues'
  | 'errors'
  | 'workers'
  | 'logs'
  | 'infra'
  | 'broadcast';

/** Where an alert's action takes its admin. */
export type AlertAction =
  | { tab: OpsTab; label: MessageKey }
  /** A page of its own, shown only to who holds `permission`. */
  | { to: string; label: MessageKey; permission: string };

/** The words and the next step of an alert. */
export function alertPresentation(
  alert: Pick<OpsAlert, 'kind' | 'contest_id'>,
): {
  title: MessageKey;
  hint: MessageKey;
  action?: AlertAction;
} {
  const kind: AlertKind = alert.kind;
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
        // The reports the alert counts, not the list as it opens by itself:
        // one can wait for hours, past the window that starts with.
        action: {
          to: issuesHref({ kind: 'report', open: true, window: 1440 }),
          label: 'ops.action.viewReports',
          permission: SYSTEM_VIEW,
        },
      };
    case 'questions_waiting':
      return {
        title: 'ops.alert.questions_waiting.title',
        hint: 'ops.alert.questions_waiting.hint',
        action: {
          // Questions in one contest open its desk; across several, the
          // contest list, where each contest's Q&A badge counts them.
          to:
            alert.contest_id != null
              ? `/contests/${alert.contest_id}/qa`
              : '/contests',
          label: 'ops.action.openQa',
          permission: CONTEST_MANAGE,
        },
      };
    case 'broadcast_silent':
    case 'broadcast_degraded':
    case 'broadcast_behind':
    case 'broadcast_not_streaming':
      return {
        title: `ops.alert.${kind}.title`,
        hint: `ops.alert.${kind}.hint`,
        // A link, not a tab, so only who may see the sources is offered it.
        action: {
          to: '/admin/system?tab=broadcast',
          label: 'ops.action.viewBroadcast',
          permission: CONTEST_MANAGE,
        },
      };
    default:
      return kind satisfies never;
  }
}

/** What a browser remembers of an alert, to tell news by (`newAlerts`). */
export type SeenAlerts = ReadonlyMap<
  AlertKind,
  Pick<OpsAlert, 'severity' | 'newest_at'>
>;

export function seenAlerts(alerts: readonly OpsAlert[]): SeenAlerts {
  return new Map(
    alerts.map((a) => [
      a.kind,
      { severity: a.severity, newest_at: a.newest_at },
    ]),
  );
}

/** Minutes without a new dead letter after which the next one is news. The
 * server uses the same number (`services::ops_alerts`), pinned by its test
 * `browsers_wait_as_long_between_dead_letters`. */
export const DEAD_LETTER_QUIET_MINUTES = 10;

/**
 * The alerts in `now` that are news after `before`: what a notification
 * announces. An alert is news when it is raised, when it turns critical,
 * and when something new came since (a later `newest_at`: another question
 * while questions already wait, another worker gone offline). The server tells its
 * alert channels news by the same rule (`services::ops_alerts::news`).
 */
export function newAlerts(
  before: SeenAlerts,
  now: readonly OpsAlert[],
): OpsAlert[] {
  return now.filter((a) => {
    const seen = before.get(a.kind);
    if (!seen) return true;
    if (a.severity === 'critical' && seen.severity !== 'critical') return true;
    if (a.newest_at == null) return false;
    const quietMs =
      a.kind === 'dead_letters' ? DEAD_LETTER_QUIET_MINUTES * 60_000 : 0;
    return (
      seen.newest_at == null ||
      Date.parse(a.newest_at) > Date.parse(seen.newest_at) + quietMs
    );
  });
}

/** Where an alert's notification takes its staff member: its action's page,
 * or its tab of the operations page (`opsPath`). */
export function alertTarget(
  alert: Pick<OpsAlert, 'kind' | 'contest_id'>,
  opsPath: string,
): string {
  const action = alertPresentation(alert).action;
  if (!action) return opsPath;
  return 'tab' in action ? `${opsPath}?tab=${action.tab}` : action.to;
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
