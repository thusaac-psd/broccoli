#!/usr/bin/env node
// Writes a contest's submissions and the similarity check's signals to a
// folder a reader can work through team by team. Reads only; needs an account
// that manages the contest.
import { mkdir, writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { parseArgs } from 'node:util';

const { values: args } = parseArgs({
  options: {
    url: { type: 'string' },
    contest: { type: 'string' },
    username: { type: 'string' },
    out: { type: 'string' },
    concurrency: { type: 'string', default: '8' },
    help: { type: 'boolean', default: false },
  },
});
const password = process.env.BROCCOLI_PASSWORD;
if (
  args.help ||
  !args.url ||
  !args.contest ||
  !args.username ||
  !args.out ||
  !password
) {
  console.error(
    'usage: BROCCOLI_PASSWORD=... node export.mjs --url https://judge.example ' +
      '--contest 5 --username admin --out /tmp/contest-5 [--concurrency 8]',
  );
  process.exit(args.help ? 0 : 2);
}
const base = args.url.replace(/\/$/, '');
const contest = Number(args.contest);
const dolos = `/api/v1/p/dolos/api/plugins/dolos/contests/${contest}`;

let token = '';
async function signIn() {
  const res = await fetch(`${base}/api/v1/auth/login`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ username: args.username, password }),
  });
  if (!res.ok)
    throw new Error(`sign-in failed: ${res.status} ${await res.text()}`);
  token = (await res.json()).token;
}

/** GET as JSON. A token that ran out during a long export is renewed once. */
async function get(path) {
  for (const renewed of [false, true]) {
    const res = await fetch(base + path, {
      headers: { authorization: `Bearer ${token}` },
    });
    if (res.status === 401 && !renewed) {
      await signIn();
      continue;
    }
    if (!res.ok)
      throw new Error(`GET ${path}: ${res.status} ${await res.text()}`);
    return res.json();
  }
}

/** Every row of a list that pages by number. */
async function pages(path) {
  const rows = [];
  for (let page = 1; ; page++) {
    const body = await get(
      `${path}${path.includes('?') ? '&' : '?'}per_page=100&page=${page}`,
    );
    rows.push(...body.data);
    if (page >= body.pagination.total_pages) return rows;
  }
}

async function inParallel(items, limit, work) {
  let next = 0;
  await Promise.all(
    Array.from({ length: limit }, async () => {
      while (next < items.length) await work(items[next++]);
    }),
  );
}

const tsv = (rows) => rows.map((row) => row.join('\t')).join('\n') + '\n';
const count = (map, key) => map.set(key, (map.get(key) ?? 0) + 1);

await signIn();
const info = await get(`/api/v1/contests/${contest}`);
const start = Date.parse(info.start_time);
const problems = await get(`/api/v1/contests/${contest}/problems`);
const label = new Map(problems.map((p) => [p.problem_id, p.label]));

const submissions = [];
for (let cursor = ''; ; ) {
  const body = await get(
    `/api/v1/contests/${contest}/submissions?per_page=100&sort_by=created_at&sort_order=asc` +
      (cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''),
  );
  submissions.push(...body.data);
  if (!body.pagination.has_more) break;
  cursor = body.pagination.next_cursor;
}
console.error(`${submissions.length} submissions`);

await mkdir(args.out, { recursive: true });
let done = 0;
await inParallel(submissions, Number(args.concurrency), async (s) => {
  const full = await get(`/api/v1/submissions/${s.id}`);
  const file = full.files[0];
  const extension = file.filename.includes('.')
    ? file.filename.split('.').pop()
    : s.language;
  s.path = join(
    'sources',
    label.get(s.problem_id) ?? String(s.problem_id),
    String(s.user_id),
    `${s.id}.${extension}`,
  );
  s.lines = full.files.reduce((n, f) => n + f.content.split('\n').length, 0);
  await mkdir(dirname(join(args.out, s.path)), { recursive: true });
  await writeFile(
    join(args.out, s.path),
    full.files.map((f) => f.content).join('\n'),
  );
  if (++done % 1000 === 0) console.error(`${done} sources`);
});

const [habits, matches, pairs] = await Promise.all([
  pages(`${dolos}/habits`),
  pages(`${dolos}/reference-matches`),
  pages(`${dolos}/pairs`),
]);
await writeFile(
  join(args.out, 'signals.json'),
  JSON.stringify({ habits, matches, pairs }, null, 1),
);

// One row per submission, oldest first.
const minute = (at) => ((Date.parse(at) - start) / 60000).toFixed(1);
await writeFile(
  join(args.out, 'manifest.tsv'),
  tsv([
    [
      'minute',
      'problem',
      'submission_id',
      'user_id',
      'username',
      'language',
      'verdict',
      'lines',
      'path',
    ],
    ...submissions.map((s) => [
      minute(s.created_at),
      label.get(s.problem_id),
      s.id,
      s.user_id,
      s.username,
      s.language,
      s.verdict ?? s.status,
      s.lines,
      s.path,
    ]),
  ]),
);

// One row per team: what to read first.
const teams = new Map();
const team = (id, username) => {
  if (!teams.has(id)) {
    teams.set(id, {
      id,
      username,
      submissions: 0,
      solved: new Set(),
      firstTry: 0,
      attempts: new Map(),
      habit: new Set(),
      structure: new Map(),
      direct: [],
      reference: new Map(),
      pair: 0,
    });
  }
  return teams.get(id);
};
for (const s of submissions) {
  const t = team(s.user_id, s.username);
  t.submissions++;
  const problem = label.get(s.problem_id);
  if (t.solved.has(problem)) continue;
  count(t.attempts, problem);
  if (s.verdict === 'Accepted') {
    t.solved.add(problem);
    if (t.attempts.get(problem) === 1) t.firstTry++;
  }
}
for (const h of habits) {
  const t = team(h.user_id, h.username);
  if (h.score != null) t.habit.add(h.label);
  if (h.structure) t.structure.set(h.label, h.structure.reference_label);
  if (h.marker) t.direct.push(`marker ${h.label} #${h.submission_id}`);
  if (h.note) t.direct.push(`note ${h.label} #${h.submission_id}`);
  if (h.stripped_from)
    t.direct.push(`strip ${h.label} #${h.stripped_from}>#${h.submission_id}`);
}
for (const m of matches) {
  const t = team(m.user_id, m.username);
  t.reference.set(
    m.label,
    Math.max(t.reference.get(m.label) ?? 0, m.similarity),
  );
}
for (const p of pairs) {
  for (const [id, name] of [
    [p.left_user, p.left_username],
    [p.right_user, p.right_username],
  ]) {
    const t = team(id, name);
    t.pair = Math.max(t.pair, p.similarity);
  }
}
const percent = (x) => Math.round(x * 100);
await writeFile(
  join(args.out, 'teams.tsv'),
  tsv([
    [
      'user_id',
      'username',
      'submissions',
      'solved',
      'first_try',
      'direct',
      'habit_problems',
      'structure_problems',
      'reference_matches',
      'top_pair',
    ],
    ...[...teams.values()]
      .sort((a, b) => a.id - b.id)
      .map((t) => [
        t.id,
        t.username,
        t.submissions,
        [...t.solved].sort().join(''),
        `${t.firstTry}/${t.solved.size}`,
        t.direct.join('; '),
        [...t.habit].sort().join(''),
        [...t.structure]
          .sort()
          .map(([problem, reference]) => `${problem}:${reference}`)
          .join(' '),
        [...t.reference]
          .map(([problem, s]) => `${problem}:${percent(s)}`)
          .join(' '),
        percent(t.pair),
      ]),
  ]),
);

// One file per team: its submissions in order, for reading.
await mkdir(join(args.out, 'timeline'), { recursive: true });
const history = new Map();
for (const s of submissions) {
  if (!history.has(s.user_id)) history.set(s.user_id, []);
  history
    .get(s.user_id)
    .push([
      minute(s.created_at),
      label.get(s.problem_id),
      s.verdict ?? s.status,
      s.lines,
      s.path,
    ]);
}
for (const [id, rows] of history) {
  await writeFile(
    join(args.out, 'timeline', `${id}.tsv`),
    tsv([['minute', 'problem', 'verdict', 'lines', 'path'], ...rows]),
  );
}
console.error(`${teams.size} teams written to ${args.out}`);
