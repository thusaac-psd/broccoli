import { useTranslation } from '@broccoli/web-sdk/i18n';
import { TABLE_HEAD_CELL, TABLE_HEAD_ROW } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useId } from 'react';
import { Bar, BarChart, CartesianGrid, Tooltip, XAxis, YAxis } from 'recharts';

import {
  ChartCard,
  TooltipCard,
  TooltipRow,
} from '@/features/ops/components/TrendCharts';

import {
  CHART_COLORS,
  type ContestReport,
  minutes,
  outcomeCount,
  reportOutcomes,
  reportTotals,
} from '../report-model';
import { useOutcomeLabel } from '../use-outcome-label';

const GRID = 'var(--color-border)';
const INK = 'var(--color-muted-foreground)';
const AXIS = {
  stroke: GRID,
  tick: { fill: INK, fontSize: 12 },
  tickLine: false,
} as const;

/** The contest's totals as one strip of compact cells. */
export function ReportCounters({ report }: { report: ContestReport }) {
  const { t } = useTranslation();
  const totals = reportTotals(report);
  const share =
    totals.submissions > 0
      ? Math.round((totals.accepted / totals.submissions) * 100)
      : 0;
  const cells: [string, string][] = [
    [t('contestReport.participants'), String(report.participants)],
    [t('contestReport.submitters'), String(report.submitters)],
    [t('contestReport.submissions'), String(totals.submissions)],
    [
      t('contestReport.accepted'),
      t('contestReport.acceptedShare', {
        count: totals.accepted,
        percent: share,
      }),
    ],
    [
      t('contestReport.problemsSolved'),
      t('contestReport.ofTotal', {
        count: totals.solvedProblems,
        total: report.problems.length,
      }),
    ],
  ];
  return (
    <dl className="grid grid-cols-2 divide-x divide-y rounded-lg border sm:grid-cols-5 sm:divide-y-0">
      {cells.map(([label, value]) => (
        <div key={label} className="px-3 py-2">
          <dt className="text-xs text-muted-foreground">{label}</dt>
          <dd className="text-lg font-semibold tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Submissions per slice of contest time, accepted ones at the bottom. */
export function TimelineChart({ report }: { report: ContestReport }) {
  const { t } = useTranslation();
  const points = report.timeline.buckets.map((b) => ({
    minute: minutes(b.start_ms),
    accepted: b.accepted,
    rejected: b.submissions - b.accepted,
  }));
  const peak = Math.max(0, ...points.map((p) => p.accepted + p.rejected));
  const bucketMinutes = minutes(report.timeline.bucket_ms);
  return (
    <ChartCard
      title={t('contestReport.timeline.title', { minutes: bucketMinutes })}
      legend={[
        {
          name: t('contestReport.timeline.accepted'),
          color: CHART_COLORS.accepted,
        },
        {
          name: t('contestReport.timeline.rejected'),
          color: CHART_COLORS.rejected,
        },
      ]}
      summary={t('contestReport.timeline.summary', { peak })}
      height="h-56"
    >
      <BarChart data={points} margin={{ top: 8, right: 8, left: -8 }}>
        <CartesianGrid stroke={GRID} vertical={false} />
        <XAxis dataKey="minute" minTickGap={24} {...AXIS} />
        <YAxis allowDecimals={false} width={44} {...AXIS} axisLine={false} />
        <Tooltip
          cursor={{ fill: 'var(--color-muted)', opacity: 0.4 }}
          content={({ active, payload, label }) =>
            active && payload?.length ? (
              <TooltipCard
                title={t('contestReport.timeline.at', {
                  from: Number(label),
                  to: Number(label) + bucketMinutes,
                })}
              >
                <TooltipRow
                  color={CHART_COLORS.accepted}
                  name={t('contestReport.timeline.accepted')}
                  value={String(payload[0]?.payload.accepted ?? 0)}
                />
                <TooltipRow
                  color={CHART_COLORS.rejected}
                  name={t('contestReport.timeline.rejected')}
                  value={String(payload[0]?.payload.rejected ?? 0)}
                />
              </TooltipCard>
            ) : null
          }
        />
        <Bar
          dataKey="accepted"
          stackId="s"
          fill={CHART_COLORS.accepted}
          isAnimationActive={false}
        />
        <Bar
          dataKey="rejected"
          stackId="s"
          fill={CHART_COLORS.rejected}
          isAnimationActive={false}
        />
      </BarChart>
    </ChartCard>
  );
}

const NUM = 'whitespace-nowrap px-3 py-2 text-right tabular-nums';

/** Each problem's people and its submissions by outcome, with totals. */
export function VerdictBreakdown({ report }: { report: ContestReport }) {
  const { t } = useTranslation();
  const outcomeLabel = useOutcomeLabel();
  const headingId = useId();
  const outcomes = reportOutcomes(report);
  const totals = reportTotals(report);
  const cell = (n: number) => (n === 0 ? '·' : n);
  return (
    <section className="space-y-2">
      <h2 id={headingId} className="text-sm font-semibold">
        {t('contestReport.breakdown.title')}
      </h2>
      {/* Many outcomes outrun a phone's width: the table scrolls, by
          keyboard too. */}
      <div
        role="region"
        aria-labelledby={headingId}
        tabIndex={0}
        className="overflow-x-auto rounded-lg border"
      >
        <table className="w-full text-sm">
          <thead>
            <tr className={TABLE_HEAD_ROW}>
              <th className={TABLE_HEAD_CELL}>
                {t('contestReport.breakdown.problem')}
              </th>
              <th className={cn(TABLE_HEAD_CELL, 'text-right')}>
                {t('contestReport.breakdown.submissions')}
              </th>
              <th className={cn(TABLE_HEAD_CELL, 'text-right')}>
                {t('contestReport.breakdown.solvedOfTried')}
              </th>
              <th className={cn(TABLE_HEAD_CELL, 'text-right')}>
                {t('contestReport.breakdown.firstSolve')}
              </th>
              {outcomes.map((o) => (
                <th key={o} className={cn(TABLE_HEAD_CELL, 'text-right')}>
                  {outcomeLabel(o)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody className="divide-y">
            {report.problems.map((p) => (
              <tr key={p.problem_id}>
                <td className="max-w-64 min-w-40 px-3 py-2">
                  <div className="flex items-baseline gap-2">
                    <span className="font-semibold">{p.label}</span>
                    <span className="truncate text-muted-foreground">
                      {p.title}
                    </span>
                  </div>
                </td>
                <td className={NUM}>{p.submissions}</td>
                <td className={NUM}>
                  {p.solved_users} / {p.attempted_users}
                </td>
                <td className={NUM}>
                  {p.first_solve_ms == null
                    ? '–'
                    : t('contestReport.minutes', {
                        n: minutes(p.first_solve_ms),
                      })}
                </td>
                {outcomes.map((o) => (
                  <td
                    key={o}
                    className={cn(
                      NUM,
                      o === 'Accepted' && 'text-green-700 dark:text-green-400',
                    )}
                  >
                    {cell(outcomeCount(p, o))}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
          <tfoot>
            <tr className="border-t bg-muted/40 font-medium">
              <td className="px-3 py-2">
                {t('contestReport.breakdown.total')}
              </td>
              <td className={NUM}>{totals.submissions}</td>
              <td className={NUM}>{report.submitters}</td>
              <td className={NUM} />
              {outcomes.map((o) => (
                <td key={o} className={NUM}>
                  {cell(
                    report.problems.reduce((n, p) => n + outcomeCount(p, o), 0),
                  )}
                </td>
              ))}
            </tr>
          </tfoot>
        </table>
      </div>
    </section>
  );
}
