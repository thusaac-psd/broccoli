import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  AlertTriangle,
  Gauge,
  Hourglass,
  MonitorSmartphone,
  Server,
  Timer,
} from 'lucide-react';

import type {
  AlertKind,
  OpsAlert,
  SystemOverviewResponse,
} from '@/features/system/types';

import type { OpsTab } from '../alerts';
import { useDuration } from '../use-duration';

type Tone = 'ok' | 'warning' | 'critical';

/** A tile's tone is the worst of the alerts about what it shows: one rule,
 * the server's, decides both. */
function toneOf(alerts: readonly OpsAlert[], kinds: AlertKind[]): Tone {
  const related = alerts.filter((a) => kinds.includes(a.kind));
  if (related.some((a) => a.severity === 'critical')) return 'critical';
  return related.length > 0 ? 'warning' : 'ok';
}

const TONE_TEXT: Record<Tone, string> = {
  ok: 'text-foreground',
  warning: 'text-amber-700 dark:text-amber-400',
  critical: 'text-destructive',
};
const TONE_RING: Record<Tone, string> = {
  ok: '',
  warning: 'border-amber-500/60',
  critical: 'border-destructive/60',
};

/** The figures contestants feel, one tile each, the headline number large. */
export function PulseTiles({
  data,
  onOpenTab,
}: {
  data: SystemOverviewResponse;
  onOpenTab: (tab: OpsTab) => void;
}) {
  const { t } = useTranslation();
  const duration = useDuration();
  const { judging, alerts, client_issues: issues } = data;
  const minutes = judging.window_minutes;
  const perMinute = (n: number) =>
    (n / minutes).toLocaleString(undefined, { maximumFractionDigits: 1 });
  const accepting = data.workers.filter((w) => w.accepting_work).length;
  const waiting =
    data.submissions_queued + data.submissions_held + data.submissions_parked;
  const systemErrors = judging.system_errors.reduce((n, e) => n + e.count, 0);
  const affected = issues.kinds.reduce((n, k) => Math.max(n, k.users), 0);

  const tiles: {
    id: string;
    label: string;
    value: string;
    detail: string;
    icon: React.ComponentType<{ className?: string }>;
    tone: Tone;
    tab?: OpsTab;
  }[] = [
    {
      id: 'latency',
      label: t('ops.tile.latency'),
      value:
        judging.latency_p95_secs == null
          ? '–'
          : duration(judging.latency_p95_secs),
      detail:
        judging.latency_p95_secs == null
          ? t('ops.tile.latencyNone', { minutes })
          : t('ops.tile.latencyDetail', {
              minutes,
              median: duration(judging.latency_p50_secs ?? 0),
            }),
      icon: Timer,
      tone: toneOf(alerts, ['verdicts_slow']),
    },
    {
      id: 'waiting',
      label: t('ops.tile.waiting'),
      value: String(waiting),
      detail: [
        judging.oldest_waiting_secs != null &&
          t('ops.tile.waitingOldest', {
            duration: duration(judging.oldest_waiting_secs),
          }),
        t('ops.tile.waitingJudging', { count: data.submissions_in_progress }),
        data.submissions_held > 0 &&
          t('ops.tile.waitingHeld', { count: data.submissions_held }),
        data.submissions_parked > 0 &&
          t('ops.tile.waitingParked', { count: data.submissions_parked }),
      ]
        .filter(Boolean)
        .join(' · '),
      icon: Hourglass,
      tone: toneOf(alerts, [
        'oldest_waiting',
        'falling_behind',
        'submissions_parked',
      ]),
    },
    {
      id: 'throughput',
      label: t('ops.tile.throughput'),
      value: perMinute(judging.judged),
      detail: t('ops.tile.throughputDetail', {
        submitted: perMinute(judging.submitted),
        minutes,
      }),
      icon: Gauge,
      tone: toneOf(alerts, ['falling_behind']),
    },
    {
      id: 'workers',
      label: t('ops.tile.workers'),
      value: String(accepting),
      detail: t('ops.tile.workersDetail', {
        live: data.workers.length,
        offline: data.offline_workers.length,
      }),
      icon: Server,
      tone: toneOf(alerts, [
        'no_workers',
        'none_accepting',
        'workers_offline',
        'incompatible_workers',
        'queue_unreachable',
      ]),
      tab: 'workers',
    },
    {
      id: 'errors',
      label: t('ops.tile.errors'),
      value: String(systemErrors),
      detail: t('ops.tile.errorsDetail', {
        minutes: judging.error_window_minutes,
      }),
      icon: AlertTriangle,
      tone: toneOf(alerts, ['system_errors']),
      tab: 'errors',
    },
    {
      id: 'issues',
      label: t('ops.tile.issues'),
      value: String(affected),
      detail: t('ops.tile.issuesDetail', {
        minutes: issues.window_minutes,
        reports: issues.open_reports,
      }),
      icon: MonitorSmartphone,
      tone: toneOf(alerts, ['contestants_disconnected', 'technical_reports']),
      tab: 'issues',
    },
  ];

  return (
    <div className="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-6">
      {tiles.map(({ id, label, value, detail, icon: Icon, tone, tab }) => {
        const body = (
          <>
            <div className="flex items-start justify-between gap-2">
              <p className="text-xs font-medium text-muted-foreground">
                {label}
              </p>
              <Icon
                className={`h-4 w-4 shrink-0 ${tone === 'ok' ? 'text-muted-foreground' : TONE_TEXT[tone]}`}
              />
            </div>
            <p
              className={`mt-1 text-2xl font-semibold tabular-nums ${TONE_TEXT[tone]}`}
            >
              {value}
            </p>
            <p className="mt-1 text-xs text-muted-foreground">{detail}</p>
          </>
        );
        return tab ? (
          <button
            key={id}
            type="button"
            onClick={() => onOpenTab(tab)}
            className={`rounded-lg border bg-card p-3 text-left ${TONE_RING[tone]} transition-colors hover:bg-muted/60 focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring`}
          >
            {body}
          </button>
        ) : (
          <div
            key={id}
            className={`rounded-lg border bg-card p-3 text-left ${TONE_RING[tone]}`}
          >
            {body}
          </div>
        );
      })}
    </div>
  );
}
