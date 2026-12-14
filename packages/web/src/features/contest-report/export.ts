import type { ScoreboardTable } from '@broccoli/web-sdk/contest';
import { type CsvTable, tableCsv } from '@broccoli/web-sdk/utils';

import { zip, type ZipEntry } from '@/lib/zip';

import {
  type BreakdownHeaders,
  breakdownTable,
  type ChartText,
  type ContestReport,
  type TimelineHeaders,
  timelineSvg,
  timelineTable,
} from './report-model';

/** Everything the report bundle writes in the viewer's language. */
export interface BundleText {
  breakdown: BreakdownHeaders;
  timeline: TimelineHeaders;
  chart: ChartText;
  /** The summary file's rows, already labelled. */
  summary: CsvTable;
}

/** `svg` drawn to a PNG at twice its size, or null where the browser cannot. */
async function svgToPng(svg: string): Promise<Blob | null> {
  const url = URL.createObjectURL(new Blob([svg], { type: 'image/svg+xml' }));
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    const canvas = document.createElement('canvas');
    canvas.width = image.naturalWidth * 2;
    canvas.height = image.naturalHeight * 2;
    const context = canvas.getContext('2d');
    if (!context) return null;
    context.scale(2, 2);
    context.drawImage(image, 0, 0);
    return await new Promise((resolve) => canvas.toBlob(resolve, 'image/png'));
  } catch {
    return null;
  } finally {
    URL.revokeObjectURL(url);
  }
}

const utf8 = (s: string) => new TextEncoder().encode(s);

/**
 * The report as one ZIP, built in the browser so it works on a venue's
 * closed network: the summary, the verdict breakdown, the submissions over
 * time (as a table, an SVG and a PNG) and the final ranking when the
 * contest's scoreboard exports one. File names stay English, so a script
 * that collects reports finds them in every language.
 */
export async function reportBundle(
  report: ContestReport,
  text: BundleText,
  ranking: ScoreboardTable | null,
): Promise<Blob> {
  const svg = timelineSvg(report, text.chart);
  const entries: ZipEntry[] = [
    { name: 'summary.csv', data: utf8(tableCsv(text.summary)) },
    {
      name: 'verdicts.csv',
      data: utf8(tableCsv(breakdownTable(report, text.breakdown))),
    },
    {
      name: 'submissions-over-time.csv',
      data: utf8(tableCsv(timelineTable(report, text.timeline))),
    },
    { name: 'submissions-over-time.svg', data: utf8(svg) },
  ];
  const png = await svgToPng(svg);
  if (png) {
    entries.push({
      name: 'submissions-over-time.png',
      data: new Uint8Array(await png.arrayBuffer()),
    });
  }
  if (ranking) {
    entries.push({ name: 'ranking.csv', data: utf8(tableCsv(ranking)) });
  }
  const bytes = zip(entries, new Date(report.generated_at));
  return new Blob([bytes], { type: 'application/zip' });
}
