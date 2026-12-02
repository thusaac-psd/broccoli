import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Timestamp } from '@broccoli/web-sdk/ui';
import { useState } from 'react';

import type { TrendMinute } from '@/features/system/types';

import { SLOW_WARNING_SECS } from '../thresholds';
import { useDuration } from '../use-duration';

// Two series that read apart for every kind of color vision, in light and
// dark: a blue and an orange.
const SUBMITTED = '#2563eb';
const JUDGED = '#ea580c';

const W = 600;
const H = 140;

interface Series {
  name: string;
  color: string;
  values: (number | null)[];
}

/** The last hour, minute by minute: arrivals against verdicts, and how
 * long verdicts took. */
export function TrendCharts({ trend }: { trend: readonly TrendMinute[] }) {
  const { t } = useTranslation();
  const duration = useDuration();
  const empty = trend.every((m) => m.submitted === 0 && m.judged === 0);

  return (
    <section className="rounded-lg border bg-card p-4">
      <h2 className="text-sm font-semibold">{t('ops.chart.title')}</h2>
      {empty ? (
        <p className="mt-3 text-sm text-muted-foreground">
          {t('ops.chart.empty')}
        </p>
      ) : (
        <div className="mt-3 grid gap-6 lg:grid-cols-2">
          <LineChart
            title={t('ops.chart.flow')}
            trend={trend}
            series={[
              {
                name: t('ops.chart.submitted'),
                color: SUBMITTED,
                values: trend.map((m) => m.submitted),
              },
              {
                name: t('ops.chart.judged'),
                color: JUDGED,
                values: trend.map((m) => m.judged),
              },
            ]}
            format={(v) => String(v)}
          />
          <LineChart
            title={t('ops.chart.latency')}
            trend={trend}
            series={[
              {
                name: t('ops.chart.latency'),
                color: SUBMITTED,
                values: trend.map((m) => m.latency_p95_secs ?? null),
              },
            ]}
            threshold={{
              value: SLOW_WARNING_SECS,
              label: t('ops.chart.threshold', {
                duration: duration(SLOW_WARNING_SECS),
              }),
            }}
            format={(v) => duration(v)}
            missing={t('ops.chart.noVerdicts')}
          />
        </div>
      )}
    </section>
  );
}

function LineChart({
  title,
  trend,
  series,
  threshold,
  format,
  missing,
}: {
  title: string;
  trend: readonly TrendMinute[];
  series: Series[];
  threshold?: { value: number; label: string };
  format: (v: number) => string;
  missing?: string;
}) {
  const { t } = useTranslation();
  const [hover, setHover] = useState<number | null>(null);
  const n = trend.length;
  const max = Math.max(
    1,
    threshold ? threshold.value * 1.2 : 0,
    ...series.flatMap((s) => s.values.filter((v): v is number => v !== null)),
  );
  const x = (i: number) => (n <= 1 ? 0 : (i / (n - 1)) * W);
  const y = (v: number) => H - (v / max) * (H - 8) - 2;

  const path = (values: (number | null)[]) => {
    let d = '';
    let pen = false;
    values.forEach((v, i) => {
      if (v === null) {
        pen = false;
        return;
      }
      d += `${pen ? 'L' : 'M'}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
      pen = true;
    });
    return d;
  };

  const point = hover === null ? null : trend[hover];
  // What the chart shows, for who cannot see it: each line's latest minute
  // and its peak.
  const summary = series
    .map((s) => {
      const values = s.values.filter((v): v is number => v !== null);
      const latest = s.values.at(-1);
      return t('ops.chart.summary', {
        series: s.name,
        latest:
          latest === null || latest === undefined
            ? (missing ?? '–')
            : format(latest),
        peak: values.length > 0 ? format(Math.max(...values)) : '–',
      });
    })
    .join(' ');
  const hoverX = hover === null ? 0 : (x(hover) / W) * 100;

  return (
    <figure>
      <figcaption className="flex flex-wrap items-baseline justify-between gap-2">
        <span className="text-xs font-medium text-muted-foreground">
          {title}
        </span>
        {series.length > 1 && (
          <span className="flex gap-3 text-xs text-muted-foreground">
            {series.map((s) => (
              <span key={s.name} className="flex items-center gap-1">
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
      </figcaption>
      {/* Pointer (mouse, pen, touch) and the arrow keys walk the minutes;
          the tooltip is then read out. */}
      <div
        className="relative mt-2 rounded focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring"
        tabIndex={0}
        role="group"
        aria-label={`${title}. ${summary}`}
        onPointerLeave={(e) => {
          if (e.pointerType === 'mouse') setHover(null);
        }}
        onPointerMove={(e) => {
          const rect = e.currentTarget.getBoundingClientRect();
          const ratio = (e.clientX - rect.left) / rect.width;
          setHover(Math.min(n - 1, Math.max(0, Math.round(ratio * (n - 1)))));
        }}
        onKeyDown={(e) => {
          const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
          if (step === undefined || n === 0) return;
          e.preventDefault();
          setHover((h) =>
            Math.min(n - 1, Math.max(0, (h ?? (step > 0 ? -1 : n)) + step)),
          );
        }}
        onBlur={() => setHover(null)}
      >
        <svg
          viewBox={`0 0 ${W} ${H}`}
          preserveAspectRatio="none"
          className="h-36 w-full overflow-visible"
          aria-hidden
        >
          {[0.25, 0.5, 0.75].map((f) => (
            <line
              key={f}
              x1={0}
              x2={W}
              y1={H * f}
              y2={H * f}
              className="stroke-border"
              strokeWidth={1}
              vectorEffect="non-scaling-stroke"
            />
          ))}
          <line
            x1={0}
            x2={W}
            y1={H}
            y2={H}
            className="stroke-muted-foreground/40"
            strokeWidth={1}
            vectorEffect="non-scaling-stroke"
          />
          {threshold && (
            <line
              x1={0}
              x2={W}
              y1={y(threshold.value)}
              y2={y(threshold.value)}
              stroke="#d97706"
              strokeDasharray="4 4"
              strokeWidth={1}
              vectorEffect="non-scaling-stroke"
            />
          )}
          {series.map((s) => (
            <path
              key={s.name}
              d={path(s.values)}
              fill="none"
              stroke={s.color}
              strokeWidth={2}
              strokeLinejoin="round"
              strokeLinecap="round"
              vectorEffect="non-scaling-stroke"
            />
          ))}
          {hover !== null && (
            <line
              x1={x(hover)}
              x2={x(hover)}
              y1={0}
              y2={H}
              className="stroke-muted-foreground/60"
              strokeWidth={1}
              vectorEffect="non-scaling-stroke"
            />
          )}
        </svg>
        {threshold && (
          <span
            className="pointer-events-none absolute left-1 rounded bg-card px-1 text-[10px] text-amber-700 dark:text-amber-400"
            style={{ top: `calc(${(y(threshold.value) / H) * 100}% - 14px)` }}
          >
            {threshold.label}
          </span>
        )}
        <span className="pointer-events-none absolute left-0 top-0 text-[10px] tabular-nums text-muted-foreground">
          {format(Math.round(max))}
        </span>
        {point && hover !== null && (
          <div
            role="status"
            className="pointer-events-none absolute top-2 z-10 min-w-32 rounded-md border bg-popover px-2 py-1.5 text-xs shadow-md"
            style={
              hoverX > 60
                ? { right: `${100 - hoverX}%`, marginRight: 8 }
                : { left: `${hoverX}%`, marginLeft: 8 }
            }
          >
            <Timestamp
              value={point.minute}
              format="time"
              className="font-medium"
            />
            {series.map((s) => {
              const v = s.values[hover];
              return (
                <div key={s.name} className="mt-0.5 flex items-center gap-1.5">
                  {series.length > 1 && (
                    <span
                      className="inline-block h-2 w-2 rounded-full"
                      style={{ backgroundColor: s.color }}
                      aria-hidden
                    />
                  )}
                  {series.length > 1 && (
                    <span className="text-muted-foreground">{s.name}</span>
                  )}
                  <span className="ml-auto font-medium tabular-nums">
                    {v === null || v === undefined ? missing : format(v)}
                  </span>
                </div>
              );
            })}
            {point.system_errors > 0 && (
              <div className="mt-0.5 text-destructive">
                {t('ops.chart.systemErrors', { count: point.system_errors })}
              </div>
            )}
          </div>
        )}
      </div>
      <div className="mt-1 flex justify-between text-[10px] text-muted-foreground">
        {trend[0] && <Timestamp value={trend[0].minute} format="time" />}
        {trend[n - 1] && (
          <Timestamp value={trend[n - 1]!.minute} format="time" />
        )}
      </div>
    </figure>
  );
}
