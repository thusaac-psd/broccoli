import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import type { ReactNode } from 'react';
import {
  Bar,
  BarChart,
  CartesianGrid,
  Line,
  LineChart,
  ReferenceLine,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts';

import type { TrendMinute } from '@/features/system/types';

import { SLOW_WARNING_SECS } from '../thresholds';
import { useDuration } from '../use-duration';

// Two series that read apart for every kind of color vision: a blue and an
// orange, each step checked against the light and the dark card. The
// variables are set on the section, per theme.
const SERIES_VARS =
  '[--ops-a:#2563eb] [--ops-b:#ea580c] dark:[--ops-a:#3b82f6] dark:[--ops-b:#ea580c]';
const SUBMITTED = 'var(--ops-a)';
const JUDGED = 'var(--ops-b)';
const ERRORS = 'var(--color-destructive)';
const WARNING = '#d97706';
const GRID = 'var(--color-border)';
const INK = 'var(--color-muted-foreground)';

const AXIS = {
  stroke: GRID,
  tick: { fill: INK, fontSize: 11 },
  tickLine: false,
} as const;

interface Point {
  at: number;
  submitted: number;
  judged: number;
  latency: number | null;
  errors: number;
}

/** The last hour, minute by minute: arrivals against verdicts, how long
 * verdicts took, and the system errors among them. */
export function TrendCharts({ trend }: { trend: readonly TrendMinute[] }) {
  const { t } = useTranslation();
  const format = useFormat();
  const duration = useDuration();
  const empty = trend.every((m) => m.submitted === 0 && m.judged === 0);
  const points: Point[] = trend.map((m) => ({
    at: new Date(m.minute).getTime(),
    submitted: m.submitted,
    judged: m.judged,
    latency: m.latency_p95_secs ?? null,
    errors: m.system_errors,
  }));
  const time = (v: number) => format.time(v);
  const xAxis = (
    <XAxis
      dataKey="at"
      type="number"
      scale="time"
      domain={['dataMin', 'dataMax']}
      tickFormatter={time}
      minTickGap={48}
      {...AXIS}
    />
  );
  const latencyTicks = niceDurationTicks(
    Math.max(SLOW_WARNING_SECS * 1.25, ...points.map((p) => p.latency ?? 0)),
  );
  const shortDuration = (v: number) =>
    v === 0
      ? '0'
      : v >= 60 && v % 60 === 0
        ? t('ops.chart.minutesShort', { n: v / 60 })
        : t('ops.chart.secondsShort', { n: v });

  if (empty) {
    return (
      <section className="rounded-lg border bg-card p-4">
        <h2 className="text-sm font-semibold">{t('ops.chart.title')}</h2>
        <p className="mt-3 text-sm text-muted-foreground">
          {t('ops.chart.empty')}
        </p>
      </section>
    );
  }

  return (
    <section className={`space-y-4 ${SERIES_VARS}`}>
      <h2 className="text-sm font-semibold">{t('ops.chart.title')}</h2>
      <ChartCard
        title={t('ops.chart.flow')}
        legend={[
          { name: t('ops.chart.submitted'), color: SUBMITTED },
          { name: t('ops.chart.judged'), color: JUDGED },
        ]}
        summary={summarize(t, [
          [t('ops.chart.submitted'), points.map((p) => p.submitted), String],
          [t('ops.chart.judged'), points.map((p) => p.judged), String],
        ])}
        height="h-56"
      >
        <LineChart data={points} margin={{ top: 8, right: 8, left: -8 }}>
          <CartesianGrid stroke={GRID} vertical={false} />
          {xAxis}
          <YAxis allowDecimals={false} width={44} {...AXIS} axisLine={false} />
          <Tooltip
            cursor={{ stroke: INK, strokeDasharray: '3 3' }}
            content={({ active, payload, label }) =>
              active && payload?.length ? (
                <TooltipCard title={time(Number(label))}>
                  <TooltipRow
                    color={SUBMITTED}
                    name={t('ops.chart.submitted')}
                    value={String(payload[0]?.payload.submitted ?? 0)}
                  />
                  <TooltipRow
                    color={JUDGED}
                    name={t('ops.chart.judged')}
                    value={String(payload[0]?.payload.judged ?? 0)}
                  />
                  {(payload[0]?.payload.errors ?? 0) > 0 && (
                    <p className="mt-1 text-destructive">
                      {t('ops.chart.systemErrors', {
                        count: payload[0]?.payload.errors ?? 0,
                      })}
                    </p>
                  )}
                </TooltipCard>
              ) : null
            }
          />
          <Line
            dataKey="submitted"
            name={t('ops.chart.submitted')}
            stroke={SUBMITTED}
            strokeWidth={2}
            dot={false}
            activeDot={{ r: 4, strokeWidth: 2, stroke: 'var(--color-card)' }}
            isAnimationActive={false}
          />
          <Line
            dataKey="judged"
            name={t('ops.chart.judged')}
            stroke={JUDGED}
            strokeWidth={2}
            dot={false}
            activeDot={{ r: 4, strokeWidth: 2, stroke: 'var(--color-card)' }}
            isAnimationActive={false}
          />
        </LineChart>
      </ChartCard>
      <div className="grid gap-4 lg:grid-cols-2">
        <ChartCard
          title={t('ops.chart.latency')}
          summary={summarize(t, [
            [
              t('ops.chart.latency'),
              points.map((p) => p.latency),
              duration,
              t('ops.chart.noVerdicts'),
            ],
          ])}
        >
          <LineChart data={points} margin={{ top: 8, right: 8, left: -8 }}>
            <CartesianGrid stroke={GRID} vertical={false} />
            {xAxis}
            <YAxis
              width={52}
              domain={[0, latencyTicks.at(-1) ?? 60]}
              ticks={latencyTicks}
              tickFormatter={shortDuration}
              {...AXIS}
              axisLine={false}
            />
            <ReferenceLine
              y={SLOW_WARNING_SECS}
              stroke={WARNING}
              strokeDasharray="4 4"
              label={{
                value: t('ops.chart.threshold', {
                  duration: duration(SLOW_WARNING_SECS),
                }),
                position: 'insideBottomRight',
                fill: WARNING,
                fontSize: 11,
              }}
            />
            <Tooltip
              cursor={{ stroke: INK, strokeDasharray: '3 3' }}
              content={({ active, payload, label }) => {
                if (!active || !payload?.length) return null;
                const v = payload[0]?.payload.latency as number | null;
                return (
                  <TooltipCard title={time(Number(label))}>
                    <TooltipRow
                      color={SUBMITTED}
                      name={t('ops.chart.p95')}
                      value={
                        v == null ? t('ops.chart.noVerdicts') : duration(v)
                      }
                    />
                  </TooltipCard>
                );
              }}
            />
            <Line
              dataKey="latency"
              stroke={SUBMITTED}
              strokeWidth={2}
              dot={false}
              activeDot={{ r: 4, strokeWidth: 2, stroke: 'var(--color-card)' }}
              isAnimationActive={false}
            />
          </LineChart>
        </ChartCard>
        <ChartCard
          title={t('ops.chart.errors')}
          summary={summarize(t, [
            [t('ops.chart.errors'), points.map((p) => p.errors), String],
          ])}
        >
          <BarChart data={points} margin={{ top: 8, right: 8, left: -8 }}>
            <CartesianGrid stroke={GRID} vertical={false} />
            <XAxis
              dataKey="at"
              tickFormatter={time}
              minTickGap={48}
              {...AXIS}
            />
            <YAxis
              allowDecimals={false}
              width={44}
              {...AXIS}
              axisLine={false}
            />
            <Tooltip
              cursor={{ fill: 'var(--color-muted)', opacity: 0.6 }}
              content={({ active, payload, label }) =>
                active && payload?.length ? (
                  <TooltipCard title={time(Number(label))}>
                    <TooltipRow
                      color={ERRORS}
                      name={t('ops.tab.errors')}
                      value={String(payload[0]?.payload.errors ?? 0)}
                    />
                  </TooltipCard>
                ) : null
              }
            />
            <Bar
              dataKey="errors"
              fill={ERRORS}
              radius={[2, 2, 0, 0]}
              isAnimationActive={false}
            />
          </BarChart>
        </ChartCard>
      </div>
    </section>
  );
}

/** Up to five ticks from zero on a round step (seconds, then minutes), so a
 * label stays short: "30 s", "2 min". */
function niceDurationTicks(max: number): number[] {
  const steps = [10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600];
  const step = steps.find((s) => max / s <= 4) ?? 3600;
  const top = Math.ceil(max / step) * step;
  return Array.from({ length: top / step + 1 }, (_, i) => i * step);
}

export function ChartCard({
  title,
  legend,
  summary,
  height = 'h-44',
  children,
}: {
  title: string;
  legend?: { name: string; color: string }[];
  summary: string;
  height?: string;
  children: ReactNode;
}) {
  return (
    <figure className="rounded-lg border bg-card p-4">
      <figcaption className="flex flex-wrap items-baseline justify-between gap-2">
        <span className="text-sm font-medium">{title}</span>
        {legend && (
          <span className="flex gap-4 text-xs text-muted-foreground">
            {legend.map((s) => (
              <span key={s.name} className="flex items-center gap-1.5">
                <span
                  className="inline-block h-0.5 w-3 rounded"
                  style={{ backgroundColor: s.color }}
                  aria-hidden
                />
                {s.name}
              </span>
            ))}
          </span>
        )}
        <span className="sr-only">{summary}</span>
      </figcaption>
      <div className={`mt-3 ${height}`}>
        <ResponsiveContainer width="100%" height="100%">
          {children}
        </ResponsiveContainer>
      </div>
    </figure>
  );
}

export function TooltipCard({
  title,
  children,
}: {
  title: string;
  children: ReactNode;
}) {
  return (
    <div className="min-w-36 rounded-md border bg-popover px-2.5 py-2 text-xs text-popover-foreground shadow-md">
      <p className="mb-1 font-medium">{title}</p>
      {children}
    </div>
  );
}

export function TooltipRow({
  color,
  name,
  value,
}: {
  color: string;
  name: string;
  value: string;
}) {
  return (
    <div className="flex items-center gap-1.5 py-0.5">
      <span
        className="inline-block h-2 w-2 rounded-full"
        style={{ backgroundColor: color }}
        aria-hidden
      />
      <span className="text-muted-foreground">{name}</span>
      <span className="ml-auto pl-3 font-medium tabular-nums">{value}</span>
    </div>
  );
}

type Translate = ReturnType<typeof useTranslation>['t'];

/** What a chart shows, for who cannot see it: each series' latest minute
 * and its peak. */
function summarize(
  t: Translate,
  series: [
    name: string,
    values: (number | null)[],
    format: (v: number) => string,
    missing?: string,
  ][],
): string {
  return series
    .map(([name, values, format, missing]) => {
      const known = values.filter((v): v is number => v !== null);
      const latest = values.at(-1);
      return t('ops.chart.summary', {
        series: name,
        latest: latest == null ? (missing ?? '–') : format(latest),
        peak: known.length > 0 ? format(Math.max(...known)) : '–',
      });
    })
    .join(' ');
}
