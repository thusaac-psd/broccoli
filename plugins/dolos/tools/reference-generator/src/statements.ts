// Where each problem's statement comes from. The platform's statement is used
// when it has one; contests that hand out the statements as a PDF leave it
// as a pointer to the PDF, so the text is then taken from a statements file
// the organiser wrote, or cut out of the PDF by the problem titles. No
// network and no PDF parsing here, so it unit-tests on its own.

import type { BriefProblem } from './plan.ts';

/**
 * Shorter than this, a statement is a stub, not a statement. Chinese is
 * dense, so a real statement can be a few lines.
 */
const MIN_STATEMENT_CHARS = 40;

/** Whether the platform's statement is missing or only points elsewhere. */
export function needsStatement(statement: string): boolean {
  const text = statement.trim();
  if (squash(text).length < MIN_STATEMENT_CHARS) return true;
  // A note that points to the PDF ("see day1.pdf", "下载附件"), not a statement.
  return text.length < 600 && /pdf|附件|下载/i.test(text);
}

/**
 * A statements file: a JSON object from problem label or id to the
 * statement's text, e.g. `{ "A": "...", "29": "..." }`.
 */
export function parseStatements(text: string): Map<string, string> {
  const value: unknown = JSON.parse(text);
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    throw new Error(
      'a statements file is a JSON object from problem label to text',
    );
  }
  const out = new Map<string, string>();
  for (const [key, statement] of Object.entries(value)) {
    if (typeof statement !== 'string') {
      throw new Error(`the statement of ${key} is not text`);
    }
    out.set(key.trim().toUpperCase(), statement);
  }
  return out;
}

/** The statement a statements file gives a problem, by label, then by id. */
export function given(
  statements: Map<string, string>,
  problem: BriefProblem,
): string | undefined {
  return (
    statements.get(problem.label.toUpperCase()) ??
    statements.get(String(problem.problem_id))
  );
}

/** Text with spacing, case and full-width forms ironed out, for matching. */
export function squash(text: string): string {
  return text
    .normalize('NFKC')
    .toLowerCase()
    .replace(/[\s\p{P}\p{S}]+/gu, '');
}

/**
 * Each problem's part of a PDF's text, by where its title starts a line.
 *
 * `lines` is the whole PDF's text, line by line, and `problems` are in
 * contest order. A title can show up more than once (a contents table on the
 * first page, a mention in another problem), so of the lines that hold each
 * title, the ones chosen are in contest order and leave each part as long as
 * they can (the largest sum of the parts' log lengths): a contents table
 * gives parts of one line each, and loses to the headings. What comes
 * before the first problem counts as a part. A problem whose
 * title no line holds gets no part.
 */
export function splitByTitles(
  lines: readonly string[],
  problems: readonly Pick<BriefProblem, 'label' | 'title'>[],
): Map<string, string> {
  const squashed = lines.map(squash);
  // Where each problem's title could start; a heading is short, so a line
  // much longer than the title is body text that mentions it.
  const candidates = problems.map((p) => {
    const title = squash(p.title);
    if (title.length < 2) return [];
    const at: number[] = [];
    squashed.forEach((line, i) => {
      if (line.includes(title) && line.length <= title.length + 24) at.push(i);
    });
    return at;
  });
  const found = problems
    .map((p, i) => ({ label: p.label, at: candidates[i] }))
    .filter((p) => p.at.length > 0);
  const out = new Map<string, string>();
  if (found.length === 0) return out;

  // best[k][j]: the best score with problem k starting at its j-th line,
  // counting the parts of problems before k. `from` remembers the choice.
  const score = (start: number, end: number) =>
    Math.log(Math.max(1, end - start));
  const best: number[][] = [];
  const from: number[][] = [];
  found.forEach((p, k) => {
    best.push([]);
    from.push([]);
    p.at.forEach((start, j) => {
      if (k === 0) {
        // What comes before the first problem (a cover, a contents table)
        // counts as a part too, so the first problem's start is chosen
        // like the others' and not pulled up to the first mention.
        best[k][j] = score(0, start);
        from[k][j] = -1;
        return;
      }
      let top = -Infinity;
      let pick = -1;
      found[k - 1].at.forEach((prev, i) => {
        if (prev >= start || best[k - 1][i] === -Infinity) return;
        const s = best[k - 1][i] + score(prev, start);
        if (s > top) {
          top = s;
          pick = i;
        }
      });
      best[k][j] = top;
      from[k][j] = pick;
    });
  });

  const last = found.length - 1;
  let top = -Infinity;
  let j = -1;
  found[last].at.forEach((start, i) => {
    const s = best[last][i] + score(start, lines.length);
    if (s > top) {
      top = s;
      j = i;
    }
  });
  if (j < 0) return out;
  const starts: number[] = [];
  for (let k = last; k >= 0; k--) {
    starts[k] = found[k].at[j];
    j = from[k][j];
  }
  found.forEach((p, k) => {
    const end = k < last ? starts[k + 1] : lines.length;
    out.set(p.label, lines.slice(starts[k], end).join('\n').trim());
  });
  return out;
}

/** Where a problem's statement comes from, for the log and the preview. */
export type Source = 'platform' | 'statements file' | 'pdf' | 'whole pdf';

export interface Resolved {
  problem: BriefProblem;
  source: Source;
}

/**
 * Each problem with the statement to send, or the reason there is none.
 * `pdfParts` are from {@link splitByTitles}; `pdfText` is the whole PDF, for
 * a problem whose title the PDF never shows as a heading.
 */
export function resolveStatements(
  problems: readonly BriefProblem[],
  statements: Map<string, string>,
  pdfParts: Map<string, string>,
  pdfText: string | undefined,
): { ready: Resolved[]; missing: BriefProblem[] } {
  const ready: Resolved[] = [];
  const missing: BriefProblem[] = [];
  for (const problem of problems) {
    const file = given(statements, problem);
    if (file?.trim()) {
      ready.push({
        problem: { ...problem, statement: file },
        source: 'statements file',
      });
      continue;
    }
    if (!needsStatement(problem.statement)) {
      ready.push({ problem, source: 'platform' });
      continue;
    }
    const part = pdfParts.get(problem.label);
    if (part && squash(part).length >= MIN_STATEMENT_CHARS) {
      ready.push({ problem: { ...problem, statement: part }, source: 'pdf' });
      continue;
    }
    if (pdfText?.trim()) {
      ready.push({
        problem: {
          ...problem,
          statement: `The statements of the whole contest follow. Solve only problem ${problem.label}, "${problem.title}".\n\n${pdfText}`,
        },
        source: 'whole pdf',
      });
      continue;
    }
    missing.push(problem);
  }
  return { ready, missing };
}
