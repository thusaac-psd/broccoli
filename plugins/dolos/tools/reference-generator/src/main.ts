#!/usr/bin/env node
// Writes AI reference solutions for a contest's problems, for the
// similarity check to compare contestants against. It runs on a machine
// with internet access, never on the contest server: export the problems
// from the similarity page (AI references, "Problems for the generator"),
// run this, and upload the file it writes on the same page.

import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { parseArgs } from 'node:util';

import Anthropic from '@anthropic-ai/sdk';
import OpenAI from 'openai';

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

const USAGE = `Usage: pnpm --filter @broccoli/dolos-reference-generator generate -- \\
  --problems contest-12-problems.json --out references.json [options]

Options:
  --provider anthropic|openai  The API to call (default anthropic). "openai" is
                               any OpenAI-compatible API: OpenAI, DeepSeek,
                               Qwen, Kimi, a local server, with --base-url.
  --model <id>                 Default claude-opus-5-5 (anthropic) or gpt-5
                               (openai).
  --base-url <url>             The OpenAI-compatible endpoint, e.g.
                               https://api.deepseek.com
  --api-key-env <name>         The environment variable holding the key
                               (default ANTHROPIC_API_KEY or OPENAI_API_KEY).
  --languages cpp,python3      Submission language ids to write in (default:
                               the two contestants used most).
  --samples <n>                Solutions per problem and language (default 3).
  --only A,C                   Only these problem labels.
  --effort low|medium|high     Anthropic effort (default medium).
  --concurrency <n>            Requests at once (default 4).

The output file is rewritten after every answer, and a rerun skips what it
already holds, so an interrupted run picks up where it stopped. Run it again
with another --provider/--model into another file to cover more AI tools.`;

interface Options {
  problems: string;
  out: string;
  provider: 'anthropic' | 'openai';
  model: string;
  baseUrl?: string;
  apiKeyEnv?: string;
  languages?: string[];
  samples: number;
  only?: string[];
  effort: 'low' | 'medium' | 'high' | 'xhigh' | 'max';
  concurrency: number;
}

function options(): Options {
  // `pnpm ... generate -- --flag` passes the `--` on.
  const args = process.argv.slice(2);
  const { values } = parseArgs({
    args: args[0] === '--' ? args.slice(1) : args,
    options: {
      problems: { type: 'string' },
      out: { type: 'string' },
      provider: { type: 'string', default: 'anthropic' },
      model: { type: 'string' },
      'base-url': { type: 'string' },
      'api-key-env': { type: 'string' },
      languages: { type: 'string' },
      samples: { type: 'string', default: '3' },
      only: { type: 'string' },
      effort: { type: 'string', default: 'medium' },
      concurrency: { type: 'string', default: '4' },
      help: { type: 'boolean', short: 'h' },
    },
  });
  const fail = (why: string): never => {
    console.error(`${why}\n\n${USAGE}`);
    process.exit(2);
  };
  if (values.help) {
    console.log(USAGE);
    process.exit(0);
  }
  if (!values.problems || !values.out)
    fail('--problems and --out are required.');
  const provider = values.provider;
  if (provider !== 'anthropic' && provider !== 'openai') {
    fail(`Unknown provider ${provider}.`);
  }
  const samples = Number(values.samples);
  const concurrency = Number(values.concurrency);
  if (!Number.isInteger(samples) || samples < 1)
    fail('--samples must be a positive whole number.');
  if (!Number.isInteger(concurrency) || concurrency < 1) {
    fail('--concurrency must be a positive whole number.');
  }
  const effort = values.effort;
  if (!['low', 'medium', 'high', 'xhigh', 'max'].includes(effort ?? '')) {
    fail(`Unknown effort ${effort}.`);
  }
  const list = (v?: string) => (v ? v.split(',') : undefined);
  // pnpm runs the script in its package; paths are the caller's.
  const path = (p: string) => resolve(process.env.INIT_CWD ?? process.cwd(), p);
  return {
    problems: path(values.problems as string),
    out: path(values.out as string),
    provider: provider as Options['provider'],
    model:
      values.model ?? (provider === 'anthropic' ? 'claude-opus-5-5' : 'gpt-5'),
    baseUrl: values['base-url'],
    apiKeyEnv: values['api-key-env'],
    languages: list(values.languages),
    samples,
    only: list(values.only),
    effort: effort as Options['effort'],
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

function anthropic(opts: Options): Ask {
  // With no key in the environment the SDK uses an `ant auth login` profile.
  const apiKey = opts.apiKeyEnv ? process.env[opts.apiKeyEnv] : undefined;
  const client = new Anthropic(apiKey ? { apiKey } : {});
  const fallback = FALLBACKS[opts.model];
  return async (text) => {
    const message = await client.beta.messages
      .stream({
        model: opts.model,
        max_tokens: 32000,
        output_config: { effort: opts.effort },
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

function openai(opts: Options): Ask {
  const keyEnv = opts.apiKeyEnv ?? 'OPENAI_API_KEY';
  const apiKey = process.env[keyEnv];
  if (!apiKey) {
    console.error(`Set ${keyEnv} to the API key.`);
    process.exit(2);
  }
  const client = new OpenAI({
    apiKey,
    ...(opts.baseUrl ? { baseURL: opts.baseUrl } : {}),
  });
  return async (text) => {
    const completion = await client.chat.completions.create({
      model: opts.model,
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

async function main() {
  const opts = options();
  const brief = JSON.parse(readFileSync(opts.problems, 'utf8')) as Brief;
  if (!Array.isArray(brief.problems)) {
    console.error(
      `${opts.problems} is not a problems file from the similarity page.`,
    );
    process.exit(2);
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
  const jobs = plan(brief, languages, opts.samples, opts.only).filter(
    (job) =>
      !have.has(
        key({
          problem_id: job.problem.problem_id,
          language: job.language,
          label: referenceLabel(opts.model, job),
        }),
      ),
  );
  console.log(
    `${opts.model}: ${jobs.length} solutions to write (${languages.join(', ')}; ${done.length} already in ${opts.out}).`,
  );

  const ask = opts.provider === 'anthropic' ? anthropic(opts) : openai(opts);
  const save = () =>
    writeFileSync(
      opts.out,
      `${JSON.stringify({ references: done }, null, 2)}\n`,
    );
  let failed = 0;
  let next = 0;
  const run = async (job: Job) => {
    const name = `${job.problem.label} ${job.language} ${job.style} #${job.sample}`;
    try {
      const source = extractCode(
        await ask(prompt(job.problem, job.language, job.style)),
      );
      if (!source.trim()) throw new Error('no code in the answer');
      done.push({
        problem_id: job.problem.problem_id,
        language: job.language,
        label: referenceLabel(opts.model, job),
        source,
      });
      save();
      console.log(`ok    ${name}`);
    } catch (error) {
      failed++;
      console.error(
        `fail  ${name}: ${error instanceof Error ? error.message : String(error)}`,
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
  save();
  console.log(
    `Wrote ${done.length} references to ${opts.out}${failed ? `; ${failed} failed, rerun to retry them` : ''}.`,
  );
  if (failed) process.exitCode = 1;
}

await main();
