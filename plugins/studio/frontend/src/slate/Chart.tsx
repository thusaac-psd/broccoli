import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';

import { scoreText } from '../cells.ts';
import { contestClock, contestLength } from '../clock.ts';
import { countedRows, hidesTotals, isScored } from '../standing.ts';
import {
  clipped,
  type LeaderLine,
  leaderLines,
  niceScale,
  problemBars,
  scoreSpread,
  solveLine,
  spreadLabels,
} from './charts.ts';
import { textEms } from './floor.ts';
import type { ChartKind } from './model.ts';
import type { SlateData } from './SlateCanvas.tsx';

/** The series colours, checked apart for colour-blind viewers and against
    both slate tones; every bar also carries its numbers. */
const SOLVED = '#25a893';
const PARTIAL = '#c98f2a';
const TRIED = '#9d82ff';

/** The leaders' colours, first to fourth, in a fixed order checked apart
    for colour-blind viewers; each line is also named at its end. */
const LEADERS = ['#338ced', '#e76624', '#00a888', '#d28e05'] as const;

/** A chart's heading row, and the room its axis labels take. */
const HEAD = 72;
const TYPE = 28;
/** The gap between the longest name and the bars. */
const NAME_GAP = 24;

/**
 * A chart of the contest so far, from the public board alone. One the
 * board cannot draw honestly (it keeps its rows to itself, or does not say
 * when solves came) draws nothing; one whose contest hides what it counts
 * says so under its heading.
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
      if (data.board?.full && hidesTotals(data.board)) {
        return <Hidden w={w} h={h} head="spread" says="scoresHidden" />;
      }
      return data.board && isScored(data.board) ? (
        <Spread w={w} h={h} data={data} />
      ) : (
        <Solves w={w} h={h} data={data} />
      );
    case 'problems':
      if (data.board?.full && data.board.problem_results_hidden) {
        return <Hidden w={w} h={h} head="problems" says="resultsHidden" />;
      }
      return <Problems w={w} h={h} data={data} />;
    case 'leaders':
      // A score carries no minute, so a scored contest's leaders show as
      // bars of where they stand now.
      if (data.board?.full && hidesTotals(data.board)) {
        return <Hidden w={w} h={h} head="scores" says="scoresHidden" />;
      }
      return data.board && isScored(data.board) ? (
        <LeaderScores w={w} h={h} data={data} />
      ) : (
        <Leaders w={w} h={h} data={data} />
      );
    default:
      return chart satisfies never;
  }
}

/** A chart of what the contest hides: its heading, and that it is hidden. */
function Hidden({
  w,
  h,
  head,
  says,
}: {
  w: number;
  h: number;
  head: 'spread' | 'problems' | 'scores';
  says: 'resultsHidden' | 'scoresHidden';
}) {
  const { t } = useTranslation();
  return (
    <svg
      className="bc-chart"
      data-chart="hidden"
      width={w}
      height={h}
      viewBox={`0 0 ${w} ${h}`}
    >
      <text className="head" x={0} y={40}>
        {t(`studio.slate.chart.${head}`)}
      </text>
      <text className="note" x={0} y={HEAD + 28}>
        {t(`studio.screen.board.${says}`)}
      </text>
    </svg>
  );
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

  const path = stepPath(line.steps, until, x, y);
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

/** What the board says of a leader: solved, and penalty where it has one. */
function standing(
  t: ReturnType<typeof useTranslation>['t'],
  line: LeaderLine,
): string {
  return line.penalty === undefined
    ? t('studio.slate.chart.leaderSolved', { solved: line.total })
    : t('studio.slate.chart.leaderStanding', {
        solved: line.total,
        penalty: line.penalty,
      });
}

/** The board's first four teams' solves over contest time, up to now or
    to the freeze. Each line ends in the team's board rank, which the key
    below repeats with the name, solved count and penalty, so tied lines
    still tell apart. */
function Leaders({ w, h, data }: { w: number; h: number; data: SlateData }) {
  const { t } = useTranslation();
  const board = data.board;
  const lines = board ? leaderLines(board, LEADERS.length) : null;
  const length = contestLength(data.contest) / 60;
  if (!board || !lines || length <= 0) return null;
  const clock = contestClock(data.contest, data.now, board.holds_from_seconds);
  const freeze =
    board.holds_from_seconds !== undefined
      ? Math.min(length, board.holds_from_seconds / 60)
      : null;
  const now = Math.min(length, clock.elapsedMs / 60_000);
  const until = board.held_back && freeze !== null ? freeze : now;
  const reached = lines.map((line) => lastCount(line.steps, until));
  const { top, step } = niceScale(Math.max(1, ...reached));

  // The key below names the teams, one to a row with its standing; each
  // line ends in its rank.
  const legend = 176;
  const left = 96;
  const right = 128;
  const bottom = 56;
  const plotW = w - left - right;
  const plotH = h - legend - HEAD - bottom;
  const x = (minute: number) => left + (minute / length) * plotW;
  const y = (count: number) => HEAD + plotH - (count / top) * plotH;
  const ends = spreadLabels(
    reached.map((count) => y(count)),
    48,
    y(0),
  );
  const hourStep = length <= 120 ? 30 : 60;
  const ticks: number[] = [];
  for (let m = 0; m <= length; m += hourStep) ticks.push(m);
  const counts: number[] = [];
  for (let c = 0; c <= top; c += step) counts.push(c);

  return (
    <div className="bc-chart-box">
      <svg
        className="bc-chart"
        data-chart="leaders"
        width={w}
        height={h - legend}
        viewBox={`0 0 ${w} ${h - legend}`}
      >
        <text className="head" x={0} y={40}>
          {t('studio.slate.chart.leaders', { count: lines.length })}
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
        {/* The leader draws last, on top where lines run together. */}
        {lines
          .map((line, i) => {
            const path = stepPath(line.steps, until, x, y);
            return (
              <path
                key={line.id}
                className="line"
                data-leader={i}
                d={path}
                stroke={LEADERS[i]}
              />
            );
          })
          .reverse()}
        {/* Ranks all alike (a tie for first) say nothing the key does not. */}
        {new Set(lines.map((line) => line.rank)).size > 1
          ? lines.map((line, i) => (
              <g key={line.id} data-leader-label={i}>
                <rect
                  x={x(until) + 16}
                  y={ends[i]! - 8}
                  width={16}
                  height={16}
                  rx={4}
                  fill={LEADERS[i]}
                />
                <text className="value" x={x(until) + 44} y={ends[i]! + 14}>
                  {line.rank}
                </text>
              </g>
            ))
          : null}
      </svg>
      <div className="bc-chart-legend bc-chart-key">
        {lines.map((line, i) => (
          <span key={line.id} data-leader-key={i}>
            <i style={{ background: LEADERS[i] }} />
            <em>{line.rank}</em>
            <b>{line.name}</b>
            <small>{standing(t, line)}</small>
          </span>
        ))}
      </div>
    </div>
  );
}

/** The board's first four teams in a scored contest, as bars of their
    score over the most a team can score. */
function LeaderScores({
  w,
  h,
  data,
}: {
  w: number;
  h: number;
  data: SlateData;
}) {
  const { t } = useTranslation();
  // The names' width as the page sets them, measured once they are drawn:
  // the bars start a fixed gap after the longest.
  const labels = useRef<(SVGTextElement | null)[]>([]);
  const [namesPx, setNamesPx] = useState<number | null>(null);
  useLayoutEffect(() => {
    const widths = labels.current.map((el) => el?.getComputedTextLength() ?? 0);
    const measured = Math.ceil(Math.max(0, ...widths));
    if (measured !== namesPx) setNamesPx(measured);
  });
  // A web font that loads after the first draw sets the names again.
  const [, setFontsLoaded] = useState(false);
  useEffect(() => {
    let live = true;
    void document.fonts.ready.then(() => {
      if (live) setFontsLoaded(true);
    });
    return () => {
      live = false;
    };
  }, []);
  const board = data.board;
  const lines = board ? leaderLines(board, LEADERS.length) : null;
  if (!board || !lines) return null;
  const maxima = board.problems.map((problem) => problem.max_score);
  const most = maxima.every((m) => m !== undefined)
    ? maxima.reduce<number>((sum, m) => sum + (m ?? 0), 0)
    : 0;
  const full = Math.max(1, most, ...lines.map((line) => line.total));
  // The names take what the longest needs, up to half the block; only
  // past that is a name cut. Until they are measured, an estimate.
  const nameCap = w * 0.5;
  const estimate = Math.max(...lines.map((line) => textEms(line.name) * TYPE));
  const nameW = Math.round(Math.min(nameCap, (namesPx ?? estimate) + NAME_GAP));
  const numbersW = 120;
  const barW = w - nameW - numbersW;
  const row = Math.min(120, (h - HEAD) / LEADERS.length);
  const bar = Math.round(row * 0.5);
  const nameEms = (nameCap - NAME_GAP) / TYPE;

  return (
    <svg
      className="bc-chart"
      data-chart="leader-scores"
      width={w}
      height={h}
      viewBox={`0 0 ${w} ${h}`}
    >
      <text className="head" x={0} y={40}>
        {t('studio.slate.chart.leadersScored', { count: lines.length })}
      </text>
      {lines.map((line, i) => {
        const top = HEAD + i * row + (row - bar) / 2;
        return (
          <g key={line.id} data-leader={i}>
            <text
              ref={(el) => {
                labels.current[i] = el;
              }}
              className="label"
              x={0}
              y={top + bar / 2}
              dominantBaseline="central"
            >
              {clipped(line.name, nameEms)}
            </text>
            <rect
              className="track"
              x={nameW}
              y={top}
              width={barW}
              height={bar}
              rx={4}
            />
            {line.total > 0 ? (
              <rect
                x={nameW}
                y={top}
                width={Math.max(4, (line.total / full) * barW)}
                height={bar}
                rx={4}
                fill={SOLVED}
              />
            ) : null}
            <text
              className="value"
              x={w}
              y={top + bar / 2}
              textAnchor="end"
              dominantBaseline="central"
            >
              {scoreText(line.total)}
            </text>
          </g>
        );
      })}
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
  // The bands' edges label the axis, every other one when there are many,
  // so the labels step evenly.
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
          </g>
        );
      })}
      {Array.from({ length: spread.teams.length + 1 }, (_, edge) => edge)
        .filter((edge) => edge % every === 0)
        .map((edge) => (
          <text
            key={edge}
            className="tick"
            data-edge={edge}
            x={left + edge * slot}
            y={HEAD + plotH + 40}
            textAnchor="middle"
          >
            {edge * spread.step}
          </text>
        ))}
    </svg>
  );
}

/** A step line's path, from 0 up to `until`. */
function stepPath(
  steps: [number, number][],
  until: number,
  x: (minute: number) => number,
  y: (count: number) => number,
): string {
  let path = `M ${x(0)} ${y(0)}`;
  for (const [minute, count] of steps) {
    if (minute > until) break;
    path += ` H ${x(minute)} V ${y(count)}`;
  }
  return `${path} H ${x(until)}`;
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
    as shares of every team counted, with "solved / tried" beside. */
function Problems({ w, h, data }: { w: number; h: number; data: SlateData }) {
  const { t } = useTranslation();
  const board = data.board;
  const bars = board ? problemBars(board) : null;
  if (!board || !bars || bars.length === 0) return null;
  const teams = Math.max(1, countedRows(board).length);
  const withPartial = isScored(board);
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
