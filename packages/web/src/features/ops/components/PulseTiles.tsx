import { useTranslation } from '@broccoli/web-sdk/i18n';
import { ChevronRight } from 'lucide-react';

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
/** One cell of the strip; the negative margins tuck its border under the
 * strip's own edge. */
const CELL = '-mb-px -mr-px px-4 py-3 text-left';

const TONE_DOT: Record<Tone, string> = {
  ok: 'hidden',
  warning: 'bg-amber-500',
  critical: 'bg-destructive',
};

/** The figures contestants feel, side by side in one strip: a label, the
 * number, one line of context. A figure in trouble wears its alert's color. */
export function PulseTiles({
  data,
  onOpenTab,
}: {
  data: SystemOverviewResponse;
  onOpenTab: (tab: OpsTab) => void;
}) {
  const { t, locale } = useTranslation();
  const duration = useDuration();
  const { judging, alerts, client_issues: issues } = data;
  const minutes = judging.window_minutes;
  const perMinute = (n: number) =>
    (n / minutes).toLocaleString(locale, { maximumFractionDigits: 1 });
  const accepting = data.workers_accepting;
  const waiting =
    data.submissions_queued + data.submissions_held + data.submissions_parked;
  const systemErrors = judging.system_errors.reduce((n, e) => n + e.count, 0);
  const affected = issues.users;

  const tiles: {
    id: string;
    label: string;
    value: string;
    detail: string;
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
      tone: toneOf(alerts, [
        'oldest_waiting',
        'falling_behind',
        'submissions_parked',
      ]),
      tab: 'queue',
    },
    {
      id: 'throughput',
      label: t('ops.tile.throughput'),
      value: perMinute(judging.judged),
      detail: t('ops.tile.throughputDetail', {
        submitted: perMinute(judging.submitted),
        minutes,
      }),
      tone: toneOf(alerts, ['falling_behind']),
    },
    {
      id: 'workers',
      label: t('ops.tile.workers'),
      value: String(accepting),
      detail: t('ops.tile.workersDetail', {
        live: data.workers_live,
        offline: data.offline_workers,
      }),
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
      tone: toneOf(alerts, ['contestants_disconnected', 'technical_reports']),
      tab: 'issues',
    },
  ];

  return (
    <div className="grid grid-cols-2 overflow-hidden rounded-lg border bg-card md:grid-cols-3 2xl:grid-cols-6 [&>*]:border-b [&>*]:border-r">
      {tiles.map(({ id, label, value, detail, tone, tab }) => {
        const body = (
          <>
            <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
              <span
                className={`h-1.5 w-1.5 shrink-0 rounded-full ${TONE_DOT[tone]}`}
                aria-hidden
              />
              {label}
              {tab && (
                <ChevronRight
                  className="ml-auto h-3.5 w-3.5 opacity-0 transition-opacity group-hover:opacity-100"
                  aria-hidden
                />
              )}
            </p>
            <p
              className={`mt-1.5 text-2xl font-semibold tracking-tight tabular-nums ${TONE_TEXT[tone]}`}
            >
              {value}
            </p>
            <p className="mt-1 line-clamp-2 text-xs text-muted-foreground">
              {detail}
            </p>
          </>
        );
        return tab ? (
          <button
            key={id}
            type="button"
            onClick={() => onOpenTab(tab)}
            className={`group ${CELL} transition-colors hover:bg-muted/50 focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring`}
          >
            {body}
          </button>
        ) : (
          <div key={id} className={CELL}>
            {body}
          </div>
        );
      })}
    </div>
  );
}
