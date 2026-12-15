/** Which of a team's feeds plays. */
export type FeedKind = 'cam' | 'screen';

/** One stretch the relay recorded without a break. */
export interface Span {
  /** When it starts, by the relay's clock, as the relay names it. */
  start: string;
  startMs: number;
  secs: number;
}

/** How far apart the start-at control's stops are, in seconds. */
export const SEEK_STEP_SECS = 10;

/**
 * The stretches in the relay's answer to `/list`, oldest first. An answer
 * that is not a list of `{ start, duration }` is an error, not an empty
 * list.
 */
export function spansOf(body: unknown): Span[] {
  if (!Array.isArray(body)) throw new Error('The relay listed no recordings');
  return body
    .map((item: unknown) => {
      const { start, duration } = (item ?? {}) as {
        start?: unknown;
        duration?: unknown;
      };
      const startMs = typeof start === 'string' ? Date.parse(start) : NaN;
      if (
        typeof start !== 'string' ||
        Number.isNaN(startMs) ||
        typeof duration !== 'number' ||
        !(duration >= 0)
      ) {
        throw new Error('The relay listed a recording it cannot describe');
      }
      return { start, startMs, secs: duration };
    })
    .sort((a, b) => a.startMs - b.startMs);
}

/** The address that lists a feed's recordings. */
export function listUrl(base: string, path: string, token: string): string {
  const query = new URLSearchParams({ path, token });
  return `${base}/list?${query.toString()}`;
}

/**
 * The address that plays `span` of a feed from `offset` seconds in to its
 * end, as fragmented MP4 a video element plays while it arrives.
 */
export function playUrl(
  base: string,
  path: string,
  span: Span,
  offset: number,
  token: string,
): string {
  const from = Math.min(Math.max(0, offset), span.secs);
  const query = new URLSearchParams({
    path,
    start: new Date(span.startMs + from * 1000).toISOString(),
    duration: String(Math.max(1, Math.ceil(span.secs - from))),
    format: 'fmp4',
    token,
  });
  return `${base}/get?${query.toString()}`;
}

/** `secs` as a clock reading: `4:05`, `1:02:09`. */
export function clockOf(secs: number): string {
  const whole = Math.max(0, Math.floor(secs));
  const h = Math.floor(whole / 3600);
  const m = Math.floor((whole % 3600) / 60);
  const s = whole % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

/** The local calendar day an instant falls on. */
const localDay = (ms: number) => new Date(ms).toDateString();

/**
 * Whether `spans` run over more than one day, so a time alone would not
 * say which: a contest across midnight, or a feed kept over several days.
 */
export function spansDays(
  spans: readonly Span[],
  dayOf: (ms: number) => string = localDay,
): boolean {
  if (spans.length === 0) return false;
  const first = dayOf(spans[0]!.startMs);
  return spans.some(
    (span) =>
      dayOf(span.startMs) !== first ||
      dayOf(span.startMs + span.secs * 1000) !== first,
  );
}

/** Whether a page served with `pageProtocol` is kept from reading `base`
    by the browser: an https page and an http relay. */
export function blockedByHttps(pageProtocol: string, base: string): boolean {
  return pageProtocol === 'https:' && base.startsWith('http:');
}
