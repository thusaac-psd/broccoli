import { useTranslation } from '@broccoli/web-sdk/i18n';

import { contestClock, contestLength } from '../clock.ts';
import {
  niceScale,
  problemBars,
  scored,
  scoreSpread,
  solveLine,
} from './charts.ts';
import type { ChartKind } from './model.ts';
import type { SlateData } from './SlateCanvas.tsx';

/** The series colours, checked apart for colour-blind viewers and against
    both slate tones; every bar also carries its numbers. */
const SOLVED = '#25a893';
const PARTIAL = '#c98f2a';
const TRIED = '#9d82ff';

/** A chart's heading row, and the room its axis labels take. */
const HEAD = 72;
const TYPE = 28;

/**
 * A chart of the contest so far, from the public board alone. One the
 * board cannot draw honestly (it keeps its rows to itself, or does not say
 * when solves came) draws nothing.
 */
export function ChartBlock({
  chart,
  w,
  h,
  data,
}: {
  chart: ChartKind;
  w: number;
  h: number;
  data: SlateData;
}) {
  switch (chart) {
    case 'solves':
      // A scored contest has no solves to count over time: the same place
      // shows how its teams spread over the scores.
      return data.board && scored(data.board) ? (
        <Spread w={w} h={h} data={data} />
      ) : (
        <Solves w={w} h={h} data={data} />
      );
    case 'problems':
      return <Problems w={w} h={h} data={data} />;
    default:
      return chart satisfies never;
  }
}

/** Problems solved over contest time, up to now or to the freeze. */
function Solves({ w, h, data }: { w: number; h: number; data: SlateData }) {
  const { t } = useTranslation();
  const board = data.board;
  const line = board ? solveLine(board) : null;
  const length = contestLength(data.contest) / 60;
  if (!board || !line || length <= 0) return null;
  const clock = contestClock(data.contest, data.now, board.holds_from_seconds);
  const freeze =
    board.holds_from_seconds !== undefined
      ? Math.min(length, board.holds_from_seconds / 60)
      : null;
  const now = Math.min(length, clock.elapsedMs / 60_000);
  const until = board.held_back && freeze !== null ? freeze : now;
  const { top, step } = niceScale(line.total);

  const left = 96;
  const right = 120;
  const bottom = 56;
  const plotW = w - left - right;
  const plotH = h - HEAD - bottom;
  const x = (minute: number) => left + (minute / length) * plotW;
  const y = (count: number) => HEAD + plotH - (count / top) * plotH;

  let path = `M ${x(0)} ${y(0)}`;
  for (const [minute, count] of line.steps) {
    if (minute > until) break;
    path += ` H ${x(minute)} V ${y(count)}`;
  }
  path += ` H ${x(until)}`;
  const hourStep = length <= 120 ? 30 : 60;
  const ticks: number[] = [];
  for (let m = 0; m <= length; m += hourStep) ticks.push(m);
  const counts: number[] = [];
  for (let c = 0; c <= top; c += step) counts.push(c);

  return (
    <svg
      className="bc-chart"
      data-chart="solves"
      width={w}
      height={h}
      viewBox={`0 0 ${w} ${h}`}
    >
      <text className="head" x={0} y={40}>
        {t('studio.slate.chart.solves')}
      </text>
      {freeze !== null && board.held_back ? (
        <text className="note" x={w} y={40} textAnchor="end">
          {t('studio.slate.chart.frozenFrom', {
            time: minuteText(t, freeze),
          })}
        </text>
      ) : null}
      {counts.map((c) => (
        <g key={c}>
          <line
            className="grid"
            x1={left}
            x2={left + plotW}
            y1={y(c)}
            y2={y(c)}
          />
          <text className="tick" x={left - 16} y={y(c) + 10} textAnchor="end">
            {c}
          </text>
        </g>
      ))}
      {ticks.map((m) => (
        <text
          key={m}
          className="tick"
          x={x(m)}
          y={HEAD + plotH + 40}
          textAnchor="middle"
        >
          {minuteText(t, m)}
        </text>
      ))}
      {freeze !== null ? (
        <>
          {board.held_back ? (
            <rect
              className="held"
              x={x(freeze)}
              y={HEAD}
              width={x(length) - x(freeze)}
              height={plotH}
            />
          ) : null}
          <line
            className="freeze"
            x1={x(freeze)}
            x2={x(freeze)}
            y1={HEAD}
            y2={HEAD + plotH}
          />
        </>
      ) : null}
      <path className="line" d={path} stroke={SOLVED} />
      <text
        className="value"
        x={x(until) + 16}
        y={y(lastCount(line.steps, until)) + 10}
      >
        {lastCount(line.steps, until)}
      </text>
    </svg>
  );
}

/** Teams by total score, in bands from 0 to the most a team can score. */
function Spread({ w, h, data }: { w: number; h: number; data: SlateData }) {
  const { t } = useTranslation();
  const board = data.board;
  const spread = board ? scoreSpread(board) : null;
  if (!board || !spread) return null;
  const most = Math.max(...spread.teams);
  const { top, step } = niceScale(most);
  const left = 96;
  const right = 24;
  const bottom = 56;
  const plotW = w - left - right;
  const plotH = h - HEAD - bottom;
  const slot = plotW / spread.teams.length;
  const gap = Math.max(2, Math.round(slot * 0.12));
  const y = (count: number) => HEAD + plotH - (count / top) * plotH;
  const counts: number[] = [];
  for (let c = 0; c <= top; c += step) counts.push(c);
  // Every other band's lower bound, and the top, label the axis.
  const every = spread.teams.length > 6 ? 2 : 1;

  return (
    <svg
      className="bc-chart"
      data-chart="spread"
      width={w}
      height={h}
      viewBox={`0 0 ${w} ${h}`}
    >
      <text className="head" x={0} y={40}>
        {t('studio.slate.chart.spread')}
      </text>
      {counts.map((c) => (
        <g key={c}>
          <line
            className="grid"
            x1={left}
            x2={left + plotW}
            y1={y(c)}
            y2={y(c)}
          />
          <text className="tick" x={left - 16} y={y(c) + 10} textAnchor="end">
            {c}
          </text>
        </g>
      ))}
      {spread.teams.map((teams, band) => {
        const x = left + band * slot + gap / 2;
        return (
          <g key={band} data-band={band}>
            {teams > 0 ? (
              <>
                <rect
                  x={x}
                  y={y(teams)}
                  width={slot - gap}
                  height={HEAD + plotH - y(teams)}
                  rx={4}
                  fill={SOLVED}
                />
                <text
                  className="value"
                  x={x + (slot - gap) / 2}
                  y={y(teams) - 12}
                  textAnchor="middle"
                >
                  {teams}
                </text>
              </>
            ) : null}
            {band % every === 0 ? (
              <text
                className="tick"
                x={left + band * slot}
                y={HEAD + plotH + 40}
                textAnchor="middle"
              >
                {band * spread.step}
              </text>
            ) : null}
          </g>
        );
      })}
      <text
        className="tick"
        x={left + plotW}
        y={HEAD + plotH + 40}
        textAnchor="middle"
      >
        {spread.top}
      </text>
    </svg>
  );
}

/** The count a step line has reached by `minute`. */
const lastCount = (steps: [number, number][], minute: number): number =>
  steps.filter(([m]) => m <= minute).pop()?.[1] ?? 0;

/** A contest minute as an axis reads it: "0", "1 h", "1 h 30 min". */
function minuteText(
  t: ReturnType<typeof useTranslation>['t'],
  minutes: number,
): string {
  const whole = Math.round(minutes);
  const hours = Math.floor(whole / 60);
  const rest = whole % 60;
  if (whole === 0) return '0';
  if (hours === 0) return t('studio.slate.stats.minutes', { minutes: rest });
  if (rest === 0) return t('studio.slate.stats.hours', { hours });
  return t('studio.slate.stats.hoursMinutes', { hours, minutes: rest });
}

/** Each problem's teams: solved, partly scored, and tried without either,
    as shares of every team on the board, with "solved / tried" beside. */
function Problems({ w, h, data }: { w: number; h: number; data: SlateData }) {
  const { t } = useTranslation();
  const board = data.board;
  const bars = board ? problemBars(board) : null;
  if (!board || !bars || bars.length === 0) return null;
  const teams = Math.max(1, board.rows.length);
  const withPartial = scored(board);
  const legend = 56;
  const row = Math.min(56, Math.max(20, (h - HEAD - legend) / bars.length));
  const bar = Math.max(12, Math.round(row * 0.62));
  const size = Math.max(16, Math.min(TYPE, Math.round(row * 0.55)));
  const labelW = 72;
  const numbersW = 168;
  const barW = w - labelW - numbersW;
  const share = (n: number) => (n / teams) * barW;
  // The legend names only what a bar shows.
  const series = [
    { key: 'solved', colour: SOLVED, shown: bars.some((b) => b.solved > 0) },
    {
      key: 'partial',
      colour: PARTIAL,
      shown: withPartial && bars.some((b) => b.partial > 0),
    },
    {
      key: 'tried',
      colour: TRIED,
      shown: bars.some((b) => b.tried > b.solved + b.partial),
    },
  ].filter((s) => s.shown);

  return (
    <div className="bc-chart-box">
      <svg
        className="bc-chart"
        data-chart="problems"
        width={w}
        height={h - legend}
        viewBox={`0 0 ${w} ${h - legend}`}
      >
        <text className="head" x={0} y={40}>
          {t('studio.slate.chart.problems')}
        </text>
        <text className="note" x={w} y={40} textAnchor="end">
          {t('studio.slate.chart.solvedTried')}
        </text>
        {bars.map((line, i) => {
          const top = HEAD + i * row + (row - bar) / 2;
          const solved = share(line.solved);
          const partial = share(line.partial);
          const rest = share(line.tried - line.solved - line.partial);
          const parts = [
            { w: solved, colour: SOLVED },
            { w: partial, colour: PARTIAL },
            { w: rest, colour: TRIED },
          ].filter((part) => part.w > 0);
          let at = labelW;
          return (
            <g key={line.id} data-problem={line.label}>
              <text
                className="label"
                x={0}
                y={top + bar / 2}
                dominantBaseline="central"
                style={{ fontSize: size }}
              >
                {line.label}
              </text>
              <rect
                className="track"
                x={labelW}
                y={top}
                width={barW}
                height={bar}
                rx={4}
              />
              {parts.map((part, j) => {
                // A 2 px gap of the ground between two segments.
                const gap = j < parts.length - 1 ? 2 : 0;
                const rect = (
                  <rect
                    key={part.colour}
                    x={at}
                    y={top}
                    width={Math.max(2, part.w - gap)}
                    height={bar}
                    rx={4}
                    fill={part.colour}
                  />
                );
                at += part.w;
                return rect;
              })}
              <text
                className="count"
                x={w}
                y={top + bar / 2}
                textAnchor="end"
                dominantBaseline="central"
                style={{ fontSize: size }}
              >
                {t('studio.slate.chart.count', {
                  solved: line.solved,
                  tried: line.tried,
                })}
              </text>
            </g>
          );
        })}
      </svg>
      <div className="bc-chart-legend">
        {series.map((s) => (
          <span key={s.key}>
            <i style={{ background: s.colour }} />
            {t(`studio.slate.chart.legend.${s.key}`)}
          </span>
        ))}
      </div>
    </div>
  );
}
