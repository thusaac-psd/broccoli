#!/usr/bin/env node
// Writes AI reference solutions for a contest's problems, for the
// similarity check to compare contestants against. It runs on a machine
// with internet access, never on the contest server: export the problems
// from the similarity page (AI references, "Problems for the generator"),
// run this, and upload the file it writes on the same page.

import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

import Anthropic from '@anthropic-ai/sdk';
import OpenAI from 'openai';

import { pdfLines } from './pdf.ts';
import {
  type Brief,
  extractCode,
  type Job,
  pickLanguages,
  plan,
  prompt,
  type Reference,
  referenceLabel,
} from './plan.ts';
import {
  defaultModel,
  keyEnv,
  parseProviders,
  type Provider,
  providerName,
  runnable,
} from './providers.ts';
import {
  parseStatements,
  resolveStatements,
  splitByTitles,
} from './statements.ts';

const USAGE = `Usage: pnpm --filter @broccoli/dolos-reference-generator generate -- \\
  --problems contest-12-problems.json --out references.json [options]

Which AI to ask (one provider from the flags, or several from a file):
  --providers <file>           A JSON array of providers, all run at once into
                               the one output file. Default: providers.json
                               beside this tool (Claude, ChatGPT, DeepSeek,
                               Qwen, Kimi, GLM, Gemini). Each runs only when
                               its key is set; the rest are skipped.
  --provider anthropic|openai  The API to call (default anthropic). "openai" is
                               any OpenAI-compatible API: OpenAI, DeepSeek,
                               Qwen, Kimi, GLM, Gemini, a local server.
  --model <id>                 Default claude-opus-5-5 (anthropic) or
                               gpt-6.3-astra (openai).
  --base-url <url>             The OpenAI-compatible endpoint, e.g.
                               https://api.deepseek.com
  --api-key-env <name>         The environment variable holding the key
                               (default ANTHROPIC_API_KEY or OPENAI_API_KEY).
  --effort low|medium|high     Anthropic effort (default medium).

Where the statements come from (when the platform's only points to a PDF):
  --pdf <file>                 The contest's statements PDF. Each problem's
                               part is found by its title.
  --pdf-password <password>    The PDF's password.
  --statements <file>          A JSON object from problem label to statement
                               text. It wins over the platform and the PDF.
  --write-statements <file>    Write the statements each problem would be sent
                               with, as a statements file, and stop. Check it,
                               fix it, and pass it back with --statements.

What to write:
  --languages cpp,python3      Submission language ids to write in (default:
                               the two contestants used most).
  --samples <n>                Solutions per problem, language and provider
                               (default 3).
  --only A,C                   Only these problem labels.
  --concurrency <n>            Requests at once per provider (default 4).

The output file is rewritten after every answer, and a rerun skips what it
already holds, so an interrupted run picks up where it stopped.`;

type Effort = NonNullable<Provider['effort']>;

interface Options {
  problems: string;
  out: string;
  providers: Provider[];
  effort: Effort;
  pdf?: string;
  pdfPassword?: string;
  statements?: string;
  writeStatements?: string;
  languages?: string[];
  samples: number;
  only?: string[];
  concurrency: number;
}

function fail(why: string): never {
  console.error(`${why}\n\n${USAGE}`);
  process.exit(2);
}

function options(): Options {
  // `pnpm ... generate -- --flag` passes the `--` on.
  const args = process.argv.slice(2);
  const { values } = parseArgs({
    args: args[0] === '--' ? args.slice(1) : args,
    options: {
      problems: { type: 'string' },
      out: { type: 'string' },
      providers: { type: 'string' },
      provider: { type: 'string' },
      model: { type: 'string' },
      'base-url': { type: 'string' },
      'api-key-env': { type: 'string' },
      effort: { type: 'string', default: 'medium' },
      pdf: { type: 'string' },
      'pdf-password': { type: 'string' },
      statements: { type: 'string' },
      'write-statements': { type: 'string' },
      languages: { type: 'string' },
      samples: { type: 'string', default: '3' },
      only: { type: 'string' },
      concurrency: { type: 'string', default: '4' },
      help: { type: 'boolean', short: 'h' },
    },
  });
  if (values.help) {
    console.log(USAGE);
    process.exit(0);
  }
  if (!values.problems) fail('--problems is required.');
  if (!values.out && !values['write-statements']) fail('--out is required.');
  const samples = Number(values.samples);
  const concurrency = Number(values.concurrency);
  if (!Number.isInteger(samples) || samples < 1)
    fail('--samples must be a positive whole number.');
  if (!Number.isInteger(concurrency) || concurrency < 1) {
    fail('--concurrency must be a positive whole number.');
  }
  const effort = values.effort as Effort;
  if (!['low', 'medium', 'high', 'xhigh', 'max'].includes(effort)) {
    fail(`Unknown effort ${effort}.`);
  }
  const list = (v?: string) => (v ? v.split(',') : undefined);
  // pnpm runs the script in its package; paths are the caller's.
  const path = (p: string) => resolve(process.env.INIT_CWD ?? process.cwd(), p);
  const optional = (p?: string) => (p ? path(p) : undefined);

  let providers: Provider[];
  const single =
    values.provider ||
    values.model ||
    values['base-url'] ||
    values['api-key-env'];
  if (values.providers || !single) {
    if (single) {
      fail('Name the providers in --providers or with the flags, not both.');
    }
    const file = values.providers
      ? path(values.providers)
      : fileURLToPath(new URL('../providers.json', import.meta.url));
    try {
      providers = parseProviders(readFileSync(file, 'utf8'));
    } catch (error) {
      fail(`${file}: ${(error as Error).message}`);
    }
  } else {
    const provider = values.provider ?? 'anthropic';
    if (provider !== 'anthropic' && provider !== 'openai') {
      fail(`Unknown provider ${provider}.`);
    }
    providers = [
      {
        provider,
        model: values.model ?? defaultModel(provider),
        base_url: values['base-url'],
        api_key_env: values['api-key-env'],
      },
    ];
  }
  return {
    problems: path(values.problems as string),
    out: path(values.out ?? ''),
    providers,
    effort,
    pdf: optional(values.pdf),
    pdfPassword: values['pdf-password'],
    statements: optional(values.statements),
    writeStatements: optional(values['write-statements']),
    languages: list(values.languages),
    samples,
    only: list(values.only),
    concurrency,
  };
}

/** Models that take the server-side refusal fallback, and the form each takes. */
const FALLBACKS: Record<string, 'default'> = {
  'claude-fable-5-2': 'default',
  'claude-fable-5-1': 'default',
  'claude-opus-5-5': 'default',
  'claude-opus-5': 'default',
  'claude-sonnet-5-5': 'default',
};

type Ask = (text: string) => Promise<string>;

function anthropic(p: Provider, effort: Effort): Ask {
  const env = keyEnv(p);
  const apiKey = env ? process.env[env] : undefined;
  const client = new Anthropic(apiKey ? { apiKey } : {});
  const fallback = FALLBACKS[p.model];
  return async (text) => {
    const message = await client.beta.messages
      .stream({
        model: p.model,
        max_tokens: 32000,
        output_config: { effort: p.effort ?? effort },
        ...(fallback
          ? { betas: ['server-side-fallback-2026-07-01'], fallbacks: fallback }
          : {}),
        messages: [{ role: 'user', content: text }],
      })
      .finalMessage();
    if (message.stop_reason === 'refusal') {
      throw new Error(
        `declined (${message.stop_details?.category ?? 'no category'})`,
      );
    }
    if (message.stop_reason === 'max_tokens')
      throw new Error('answer cut off at max_tokens');
    return message.content
      .flatMap((block) => (block.type === 'text' ? [block.text] : []))
      .join('\n');
  };
}

function openai(p: Provider): Ask {
  const client = new OpenAI({
    apiKey: process.env[keyEnv(p) as string],
    ...(p.base_url ? { baseURL: p.base_url } : {}),
  });
  return async (text) => {
    const completion = await client.chat.completions.create({
      model: p.model,
      messages: [{ role: 'user', content: text }],
    });
    const choice = completion.choices[0];
    if (!choice?.message.content)
      throw new Error(`empty answer (${choice?.finish_reason ?? 'no choice'})`);
    if (choice.finish_reason === 'length')
      throw new Error('answer cut off at the length limit');
    return choice.message.content;
  };
}

function key(r: {
  problem_id: number;
  language: string;
  label: string;
}): string {
  return `${r.problem_id}\u0000${r.language}\u0000${r.label}`;
}

/** The brief with each problem's statement from the best source there is. */
async function statements(opts: Options, brief: Brief): Promise<Brief> {
  let given = new Map<string, string>();
  if (opts.statements) {
    try {
      given = parseStatements(readFileSync(opts.statements, 'utf8'));
    } catch (error) {
      fail(`${opts.statements}: ${(error as Error).message}`);
    }
  }
  let parts = new Map<string, string>();
  let whole: string | undefined;
  if (opts.pdf) {
    let lines: string[];
    try {
      lines = await pdfLines(opts.pdf, opts.pdfPassword);
    } catch (error) {
      fail(`Cannot read the PDF: ${(error as Error).message}`);
    }
    parts = splitByTitles(lines, brief.problems);
    whole = lines.join('\n');
  }
  const { ready, missing } = resolveStatements(
    brief.problems,
    given,
    parts,
    whole,
  );
  for (const r of ready) {
    console.log(`statement ${r.problem.label}: ${r.source}`);
  }
  for (const p of missing) {
    console.error(
      `statement ${p.label}: none (the platform's only points elsewhere); pass --pdf or --statements. Skipping ${p.label}.`,
    );
  }
  return { ...brief, problems: ready.map((r) => r.problem) };
}

async function main() {
  const opts = options();
  const brief = JSON.parse(readFileSync(opts.problems, 'utf8')) as Brief;
  if (!Array.isArray(brief.problems)) {
    fail(`${opts.problems} is not a problems file from the similarity page.`);
  }
  const ready = await statements(opts, brief);

  if (opts.writeStatements) {
    const out = Object.fromEntries(
      ready.problems.map((p) => [p.label, p.statement]),
    );
    writeFileSync(opts.writeStatements, `${JSON.stringify(out, null, 2)}\n`);
    console.log(
      `Wrote ${ready.problems.length} statements to ${opts.writeStatements}.`,
    );
    return;
  }

  // Keys are checked before the first request, so a run never stops
  // halfway for one.
  const { run: providers, skipped } = runnable(opts.providers, process.env);
  for (const s of skipped) {
    console.log(`skip  ${s.name}: set ${s.env} to include it.`);
  }
  if (providers.length === 0) {
    fail(
      `No API key is set. Set at least one of ${skipped.map((s) => s.env).join(', ')}.`,
    );
  }

  const languages = pickLanguages(brief, opts.languages);
  const done: Reference[] = existsSync(opts.out)
    ? (
        JSON.parse(readFileSync(opts.out, 'utf8')) as {
          references: Reference[];
        }
      ).references
    : [];
  const have = new Set(done.map(key));
  const save = () =>
    writeFileSync(
      opts.out,
      `${JSON.stringify({ references: done }, null, 2)}\n`,
    );
  let failed = 0;

  // Each provider runs its own pool, so a slow or failing one holds up no other.
  const runs = providers.map(async (p) => {
    const name = providerName(p);
    const jobs = plan(ready, languages, opts.samples, opts.only).filter(
      (job) =>
        !have.has(
          key({
            problem_id: job.problem.problem_id,
            language: job.language,
            label: referenceLabel(name, job),
          }),
        ),
    );
    console.log(
      `${name}: ${jobs.length} solutions to write (${languages.join(', ')}).`,
    );
    const ask =
      p.provider === 'anthropic' ? anthropic(p, opts.effort) : openai(p);
    let next = 0;
    const run = async (job: Job) => {
      const what = `${name} ${job.problem.label} ${job.language} ${job.style} #${job.sample}`;
      try {
        const source = extractCode(
          await ask(prompt(job.problem, job.language, job.style)),
        );
        if (!source.trim()) throw new Error('no code in the answer');
        done.push({
          problem_id: job.problem.problem_id,
          language: job.language,
          label: referenceLabel(name, job),
          source,
        });
        save();
        console.log(`ok    ${what}`);
      } catch (error) {
        failed++;
        console.error(
          `fail  ${what}: ${error instanceof Error ? error.message : String(error)}`,
        );
      }
    };
    await Promise.all(
      Array.from(
        { length: Math.min(opts.concurrency, jobs.length) },
        async () => {
          while (next < jobs.length) await run(jobs[next++]);
        },
      ),
    );
  });
  await Promise.all(runs);
  save();
  console.log(
    `Wrote ${done.length} references to ${opts.out}${failed ? `; ${failed} failed, rerun to retry them` : ''}.`,
  );
  if (failed) process.exitCode = 1;
}

await main();
