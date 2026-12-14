import type { ApiSchemas } from '@broccoli/web-sdk/api';
import type { CsvTable } from '@broccoli/web-sdk/utils';

export type ContestReport = ApiSchemas['ContestReport'];
export type ReportProblem = ApiSchemas['ReportProblem'];

/**
 * The host's outcomes in the order a breakdown lists them: the accepted
 * first, then the rejections by how far the program got, then what ended
 * without a verdict. A plugin's own verdict comes after them, by name, and
 * submissions still being judged come last.
 */
const OUTCOME_ORDER = [
  'Accepted',
  'WrongAnswer',
  'TimeLimitExceeded',
  'MemoryLimitExceeded',
  'RuntimeError',
  'CompilationError',
  'SystemError',
  'Skipped',
  'Cancelled',
];
const PENDING = 'Pending';

/** Every outcome some problem's submissions ended with, in breakdown order. */
export function reportOutcomes(report: Pick<ContestReport, 'problems'>) {
  const seen = new Set(
    report.problems.flatMap((p) => p.outcomes.map((o) => o.outcome)),
  );
  const known = OUTCOME_ORDER.filter((o) => seen.has(o));
  const custom = [...seen]
    .filter((o) => !OUTCOME_ORDER.includes(o) && o !== PENDING)
    .sort();
  return [...known, ...custom, ...(seen.has(PENDING) ? [PENDING] : [])];
}

/** How many of `problem`'s submissions ended with `outcome`. */
export function outcomeCount(problem: ReportProblem, outcome: string): number {
  return problem.outcomes.find((o) => o.outcome === outcome)?.count ?? 0;
}

/** Whole minutes of contest time, as a scoreboard counts a solve time. */
export function minutes(ms: number): number {
  return Math.floor(ms / 60_000);
}

/** The contest's totals, over every problem. */
export function reportTotals(report: Pick<ContestReport, 'problems'>) {
  let submissions = 0;
  let accepted = 0;
  let pending = 0;
  let solvedProblems = 0;
  for (const p of report.problems) {
    submissions += p.submissions;
    accepted += outcomeCount(p, 'Accepted');
    pending += outcomeCount(p, PENDING);
    if (p.solved_users > 0) solvedProblems++;
  }
  return { submissions, accepted, pending, solvedProblems };
}

/** The breakdown table's column names, in the viewer's language. */
export interface BreakdownHeaders {
  label: string;
  problem: string;
  submissions: string;
  tried: string;
  solved: string;
  firstSolve: string;
  total: string;
  outcome: (outcome: string) => string;
}

/**
 * The verdict breakdown as a table: one row per problem (its label and
 * title, submissions, people who tried and solved it, the first solve in
 * minutes, then its submissions by outcome), then a row of totals.
 */
export function breakdownTable(
  report: Pick<ContestReport, 'problems' | 'submitters'>,
  headers: BreakdownHeaders,
): CsvTable {
  const outcomes = reportOutcomes(report);
  const rows = report.problems.map((p) => [
    p.label,
    p.title,
    p.submissions,
    p.attempted_users,
    p.solved_users,
    p.first_solve_ms == null ? null : minutes(p.first_solve_ms),
    ...outcomes.map((o) => outcomeCount(p, o)),
  ]);
  const totals = [
    headers.total,
    null,
    reportTotals(report).submissions,
    report.submitters,
    null,
    null,
    ...outcomes.map((o) =>
      report.problems.reduce((n, p) => n + outcomeCount(p, o), 0),
    ),
  ];
  return {
    columns: [
      headers.label,
      headers.problem,
      headers.submissions,
      headers.tried,
      headers.solved,
      headers.firstSolve,
      ...outcomes.map(headers.outcome),
    ],
    rows: [...rows, totals],
  };
}

/** The timeline table's column names, in the viewer's language. */
export interface TimelineHeaders {
  minute: string;
  submissions: string;
  accepted: string;
  rejected: string;
}

/**
 * Submissions over time as a table: each slice's start in minutes of
 * contest time, its submissions, the accepted ones and the rest.
 */
export function timelineTable(
  report: Pick<ContestReport, 'timeline'>,
  headers: TimelineHeaders,
): CsvTable {
  return {
    columns: [
      headers.minute,
      headers.submissions,
      headers.accepted,
      headers.rejected,
    ],
    rows: report.timeline.buckets.map((b) => [
      minutes(b.start_ms),
      b.submissions,
      b.accepted,
      b.submissions - b.accepted,
    ]),
  };
}

/** The words the timeline chart's picture carries. */
export interface ChartText {
  title: string;
  accepted: string;
  rejected: string;
  /** The x axis's name. */
  axis: string;
}

const escapeXml = (s: string) =>
  s.replace(
    /[<>&"]/gu,
    (c) => ({ '<': '&lt;', '>': '&gt;', '&': '&amp;', '"': '&quot;' })[c]!,
  );

/** About how wide `text` sets at `size` px: a Han or other wide character
 * takes about the font's size, a Latin one about half of it. */
export function textWidth(text: string, size: number): number {
  let width = 0;
  for (const c of text)
    width += c.codePointAt(0)! >= 0x2e80 ? size : size * 0.6;
  return width;
}

/** About `count` round steps from 0 to at least `max`. */
export function niceTicks(max: number, count = 5): number[] {
  if (max <= 0) return [0, 1];
  const raw = max / count;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((m) => m * power).find((s) => s >= raw) ?? raw;
  const ticks = [];
  for (let v = 0; v < max + step; v += step) ticks.push(v);
  return ticks;
}

/** The chart's colours: an accepted green and a neutral slate, which read
 * apart for every kind of colour vision and print in greyscale. */
export const CHART_COLORS = { accepted: '#16a34a', rejected: '#94a3b8' };

/**
 * The submissions-over-time chart as a standalone SVG document: a stacked
 * bar per slice (accepted on the bottom, the rest above), a y axis of round
 * counts, an x axis in minutes of contest time and a legend. Light and
 * self-contained, so it reads the same in a file viewer, a slide or print.
 */
export function timelineSvg(
  report: Pick<ContestReport, 'timeline' | 'title'>,
  text: ChartText,
): string {
  const width = 960;
  const height = 420;
  const left = 56;
  const right = 16;
  const top = 64;
  const bottom = 56;
  const plotW = width - left - right;
  const plotH = height - top - bottom;
  const buckets = report.timeline.buckets;
  const max = Math.max(0, ...buckets.map((b) => b.submissions));
  const ticks = niceTicks(max);
  const yMax = ticks.at(-1)!;
  const y = (v: number) => top + plotH - (v / yMax) * plotH;
  const slot = plotW / Math.max(1, buckets.length);
  const barW = Math.max(1, slot * 0.8);
  const font = 'font-family="system-ui, sans-serif"';

  const parts: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">`,
    `<rect width="${width}" height="${height}" fill="#ffffff"/>`,
    `<text x="${left}" y="28" ${font} font-size="16" font-weight="600" fill="#0f172a">${escapeXml(text.title)} · ${escapeXml(report.title)}</text>`,
  ];
  // Legend.
  let lx = left;
  for (const [color, label] of [
    [CHART_COLORS.accepted, text.accepted],
    [CHART_COLORS.rejected, text.rejected],
  ] as const) {
    parts.push(
      `<rect x="${lx}" y="40" width="10" height="10" fill="${color}"/>`,
      `<text x="${lx + 14}" y="49" ${font} font-size="12" fill="#334155">${escapeXml(label)}</text>`,
    );
    lx += 32 + textWidth(label, 12);
  }
  for (const v of ticks) {
    parts.push(
      `<line x1="${left}" x2="${width - right}" y1="${y(v)}" y2="${y(v)}" stroke="#e2e8f0"/>`,
      `<text x="${left - 8}" y="${y(v) + 4}" ${font} font-size="11" fill="#64748b" text-anchor="end">${v}</text>`,
    );
  }
  const labelEvery = Math.max(1, Math.ceil(buckets.length / 12));
  buckets.forEach((b, i) => {
    const x = left + i * slot + (slot - barW) / 2;
    const rejected = b.submissions - b.accepted;
    if (b.accepted > 0) {
      parts.push(
        `<rect x="${x}" y="${y(b.accepted)}" width="${barW}" height="${y(0) - y(b.accepted)}" fill="${CHART_COLORS.accepted}"/>`,
      );
    }
    if (rejected > 0) {
      parts.push(
        `<rect x="${x}" y="${y(b.submissions)}" width="${barW}" height="${y(b.accepted) - y(b.submissions)}" fill="${CHART_COLORS.rejected}"/>`,
      );
    }
    if (i % labelEvery === 0) {
      parts.push(
        `<text x="${left + i * slot}" y="${top + plotH + 18}" ${font} font-size="11" fill="#64748b">${minutes(b.start_ms)}</text>`,
      );
    }
  });
  parts.push(
    `<line x1="${left}" x2="${width - right}" y1="${y(0)}" y2="${y(0)}" stroke="#94a3b8"/>`,
    `<text x="${left + plotW / 2}" y="${height - 14}" ${font} font-size="12" fill="#334155" text-anchor="middle">${escapeXml(text.axis)}</text>`,
    '</svg>',
  );
  return parts.join('');
}
