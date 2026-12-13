// What to ask a model for and how to read its answer. No network here, so
// it unit-tests on its own.

/** A problem as the similarity page exports it ("Problems for the generator"). */
export interface BriefProblem {
  problem_id: number;
  label: string;
  title: string;
  statement: string;
  /** Milliseconds. */
  time_limit: number;
  /** KiB. */
  memory_limit: number;
}

export interface Brief {
  contest_id: number;
  problems: BriefProblem[];
  /** Languages contestants submitted in, most used first. */
  languages: string[];
}

/** One reference, as the similarity page uploads it. */
export interface Reference {
  problem_id: number;
  language: string;
  label: string;
  source: string;
}

/**
 * How a contestant might ask. Each sample of a problem uses the next style,
 * so the references cover the shapes of code contestants are likely to get
 * back, not one model's favourite answer repeated.
 */
export const STYLES = ['direct', 'student', 'explained'] as const;
export type Style = (typeof STYLES)[number];

/** The name a prompt uses for a submission language id. */
export function languageName(id: string): string {
  const lang = id.toLowerCase();
  if (/^(cpp|c\+\+|g\+\+|gnu\+\+|clang\+\+|cxx|cc)/.test(lang)) return 'C++';
  if (/^(c|gcc|clang)\d*$/.test(lang)) return 'C';
  if (/^(python|py|pypy)/.test(lang)) return 'Python 3';
  if (lang.startsWith('java') && !lang.startsWith('javascript')) return 'Java';
  if (/^(javascript|js|node)/.test(lang)) return 'JavaScript';
  if (/^(rust|rs)/.test(lang)) return 'Rust';
  if (/^(go|golang)/.test(lang)) return 'Go';
  return id;
}

/** The prompt for one sample of one problem in one language. */
export function prompt(
  problem: BriefProblem,
  language: string,
  style: Style,
): string {
  const name = languageName(language);
  const limits = `Time limit: ${problem.time_limit} ms. Memory limit: ${Math.round(problem.memory_limit / 1024)} MiB.`;
  const statement = `# ${problem.title}\n\n${limits}\n\n${problem.statement}`;
  switch (style) {
    case 'direct':
      return `Solve this competitive programming problem in ${name}. Read from standard input and write to standard output. Reply with the complete program in one code block.\n\n${statement}`;
    case 'student':
      return `I'm a high school student in an olympiad contest. Write a ${name} solution to this problem the way a contestant would, reading standard input and writing standard output. Give the full code.\n\n${statement}`;
    case 'explained':
      return `${statement}\n\nExplain the idea briefly, then give a full ${name} solution that reads standard input and writes standard output.`;
    default:
      return style satisfies never;
  }
}

/**
 * The program in a model's answer: the longest fenced code block, or the
 * whole answer when it has none.
 */
export function extractCode(answer: string): string {
  const blocks = [...answer.matchAll(/```[^\n`]*\n([\s\S]*?)```/g)].map(
    (m) => m[1],
  );
  if (blocks.length === 0) return answer.trim();
  return (
    blocks.reduce((a, b) => (b.length > a.length ? b : a)).trimEnd() + '\n'
  );
}

export interface Job {
  problem: BriefProblem;
  language: string;
  style: Style;
  /** 1-based, per problem and language. */
  sample: number;
}

/**
 * Every request to make: `samples` per problem and language, cycling the
 * prompt styles. `only` keeps the problems whose label it lists.
 */
export function plan(
  brief: Brief,
  languages: readonly string[],
  samples: number,
  only?: readonly string[],
): Job[] {
  const wanted = only?.map((l) => l.trim().toUpperCase()).filter(Boolean);
  const jobs: Job[] = [];
  for (const problem of brief.problems) {
    if (wanted?.length && !wanted.includes(problem.label.toUpperCase()))
      continue;
    for (const language of languages) {
      for (let sample = 1; sample <= samples; sample++) {
        jobs.push({
          problem,
          language,
          style: STYLES[(sample - 1) % STYLES.length],
          sample,
        });
      }
    }
  }
  return jobs;
}

/** The label a reference carries: which model, which prompt, which sample. */
export function referenceLabel(model: string, job: Job): string {
  return `${model} · ${job.style} #${job.sample}`;
}

/** The languages to ask for: the ones named, else the two most submitted, else C++ and Python. */
export function pickLanguages(
  brief: Brief,
  named?: readonly string[],
): string[] {
  const list = named?.map((l) => l.trim()).filter(Boolean);
  if (list?.length) return list;
  if (brief.languages.length > 0) return brief.languages.slice(0, 2);
  return ['cpp', 'python3'];
}
