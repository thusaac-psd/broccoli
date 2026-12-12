/**
 * The parts of one log line a reader scans for, and the parts a search
 * matched, for the log viewer to colour. A node's plain-text log writes a
 * line as its timestamp, its level, the spans it ran in with their fields,
 * the message and the event's fields:
 *
 * `2026-12-12T03:04:05.123456Z  WARN judge{submission_id=42}: Sandbox busy box=3`
 *
 * Fields carry text in quotes and, now and then, JSON; both read the same
 * here. Anything the patterns miss stays plain, so a line in another shape
 * still reads as it was written.
 */

export type LogTokenKind =
  | 'time'
  | 'level'
  | 'span'
  | 'key'
  | 'string'
  | 'number'
  | 'literal';

/** A run of a line's text: what it is, and whether the search matched it. */
export interface LogSegment {
  /** Where the segment starts in the line, in UTF-16 code units. */
  start: number;
  text: string;
  kind?: LogTokenKind;
  match?: boolean;
}

// One pass over the line. The alternatives are tried in order at each
// position, so a quoted JSON key is a key before it is a string, and a span's
// name is taken before the fields inside its braces.
const TOKEN = new RegExp(
  [
    String.raw`(?<time>^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?(?:Z|[+-]\d{2}:?\d{2})?)`,
    String.raw`(?<level>\b(?:TRACE|DEBUG|INFO|WARN|ERROR)\b)`,
    String.raw`(?<jsonKey>"(?:[^"\\]|\\.)*"(?=\s*:))`,
    String.raw`(?<string>"(?:[^"\\]|\\.)*")`,
    String.raw`(?<key>\b[A-Za-z_][\w.-]*(?==))`,
    String.raw`(?<span>\b[A-Za-z_][\w:]*(?=\{))`,
    String.raw`(?<number>(?<![\w.-])-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?(?:ms|µs|ns|s)?(?![\w.]))`,
    String.raw`(?<literal>\b(?:true|false|null|None)\b)`,
  ].join('|'),
  'g',
);

/** The tokens of `text`, every character in one segment, in order. */
export function tokenizeLog(text: string): LogSegment[] {
  const out: LogSegment[] = [];
  let at = 0;
  // Only the line's own level is coloured as one; the same word later in
  // the message is the message's.
  let levelSeen = false;
  for (const m of text.matchAll(TOKEN)) {
    const g = m.groups!;
    let kind: LogTokenKind | undefined;
    if (g.time) kind = 'time';
    else if (g.level) kind = levelSeen ? undefined : 'level';
    else if (g.jsonKey || g.key) kind = 'key';
    else if (g.string) kind = 'string';
    else if (g.span) kind = 'span';
    else if (g.number) kind = 'number';
    else if (g.literal) kind = 'literal';
    if (kind === 'level') levelSeen = true;
    if (!kind) continue;
    if (m.index > at) out.push({ start: at, text: text.slice(at, m.index) });
    out.push({ start: m.index, text: m[0], kind });
    at = m.index + m[0].length;
  }
  if (at < text.length) out.push({ start: at, text: text.slice(at) });
  return out;
}

/** A pattern for `search` as the node reads it: the trimmed text anywhere in
 * the line, ignoring case. `null` when there is nothing to find. */
export function searchPattern(search: string): RegExp | null {
  const s = search.trim();
  if (!s) return null;
  return new RegExp(s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'giu');
}

/** Where `pattern` matches in `text`, as `[start, end)` ranges in order. */
export function matchRanges(
  text: string,
  pattern: RegExp | null,
): [number, number][] {
  if (!pattern) return [];
  const ranges: [number, number][] = [];
  for (const m of text.matchAll(pattern)) {
    if (m[0].length > 0) ranges.push([m.index, m.index + m[0].length]);
  }
  return ranges;
}

/** `text` as coloured segments, each split where a search match starts or
 * ends so the match can be marked over whatever it crosses. */
export function highlightLog(
  text: string,
  pattern: RegExp | null,
): LogSegment[] {
  const tokens = tokenizeLog(text);
  const ranges = matchRanges(text, pattern);
  if (ranges.length === 0) return tokens;
  const out: LogSegment[] = [];
  let r = 0;
  let pos = 0;
  for (const token of tokens) {
    const end = pos + token.text.length;
    let at = pos;
    while (at < end) {
      while (r < ranges.length && ranges[r][1] <= at) r++;
      const range = ranges[r];
      let next: number;
      let match = false;
      if (!range || range[0] >= end) next = end;
      else if (range[0] > at) next = range[0];
      else {
        next = Math.min(range[1], end);
        match = true;
      }
      const piece: LogSegment = { start: at, text: text.slice(at, next) };
      if (token.kind) piece.kind = token.kind;
      if (match) piece.match = true;
      out.push(piece);
      at = next;
    }
    pos = end;
  }
  return out;
}
