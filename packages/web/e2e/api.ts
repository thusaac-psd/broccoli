// A stand-in for the server, so the browser checks run with no backend and
// see the same data on every run. Every API call the app makes must have an
// answer here: an unanswered one is recorded and fails the test.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { expect, type Page, type Request, type Route } from '@playwright/test';
import { parse } from 'smol-toml';

import { type Asked, askedBy } from './viewers';

// A plugin's own browser checks (`plugins/<plugin>/frontend/e2e`) import the
// runner from here: the package that has it installed.
export {
  expect,
  type Page,
  type Route,
  test,
  type WebSocketRoute,
} from '@playwright/test';

import { checkAnswers, successStatus } from './answers';
import plugin from './fixture-plugin.json' with { type: 'json' };
import registries from './fixture-registries.json' with { type: 'json' };

/** The instant every check runs at, in the browser and in the mock server. */
export const NOW = Date.parse('2026-06-01T10:00:00Z');

const at = (offsetMinutes: number) =>
  new Date(NOW + offsetMinutes * 60_000).toISOString();

const REPO = join(dirname(fileURLToPath(import.meta.url)), '../../..');

const readToml = (path: string) =>
  parse(readFileSync(join(REPO, path), 'utf8')) as Record<string, unknown>;

/**
 * The host strings of `locale`, from the language pack that declares it
 * (`[language_pack] locale`): found by the declaration, so the checks name
 * no pack.
 */
function languagePack(locale: string): Record<string, string> {
  for (const dir of readdirSync(join(REPO, 'plugins'))) {
    const path = `plugins/${dir}/plugin.toml`;
    if (!existsSync(join(REPO, path))) continue;
    const manifest = readToml(path) as {
      language_pack?: { locale?: string };
      translations?: Record<string, string>;
    };
    const file = manifest.translations?.[locale];
    if (manifest.language_pack?.locale === locale && file) {
      return readToml(`plugins/${dir}/${file}`) as Record<string, string>;
    }
  }
  throw new Error(`no language pack declares ${locale}`);
}

const ZH_CN = languagePack('zh-CN');

/**
 * The stand-in contest type every contest, problem and submission here has,
 * and the plugin that provides it. A plugin's own checks retype them to its
 * type (`MockOptions.contestType`).
 */
export const CONTEST_TYPE = 'alpha-rules';

/**
 * The headers the server sets on every `/api` response
 * (`API_CONTENT_SECURITY_POLICY` in `packages/server/src/lib.rs`), read from
 * the server's source so the app is checked under exactly what it serves.
 */
export const API_HEADERS: Record<string, string> = (() => {
  const source = readFileSync(join(REPO, 'packages/server/src/lib.rs'), 'utf8');
  const csp = /pub const API_CONTENT_SECURITY_POLICY: &str =\s*"([^"]+)";/.exec(
    source,
  )?.[1];
  if (!csp) throw new Error('API_CONTENT_SECURITY_POLICY not found');
  return {
    'content-security-policy': csp,
    'x-content-type-options': 'nosniff',
  };
})();

interface PluginWeb {
  root: string;
  entry: string;
  css?: string[];
  components?: Record<string, string>;
  slots?: unknown[];
  routes?: unknown[];
}

/**
 * A plugin of this repository as the server serves it: its manifest's web
 * part in `/plugins/active`, its translations merged into the locale's, and
 * its built frontend (`pnpm build`) under `/assets/<id>/`.
 */
function repoPlugin(id: string) {
  const manifest = readToml(`plugins/${id}/plugin.toml`) as {
    name: string;
    web: PluginWeb;
    translations?: Record<string, string>;
  };
  const { web } = manifest;
  const translations = Object.fromEntries(
    Object.entries(manifest.translations ?? {}).map(([locale, file]) => [
      locale,
      readToml(`plugins/${id}/${file}`) as Record<string, string>,
    ]),
  );
  return {
    id,
    root: join(REPO, 'plugins', id, web.root),
    translations,
    active: {
      id,
      name: manifest.name,
      entry: `/assets/${id}/${web.entry}`,
      components: web.components ?? {},
      slots: web.slots ?? [],
      routes: web.routes ?? [],
      css: (web.css ?? []).map((file) => `/assets/${id}/${file}`),
    },
  };
}

type RepoPlugin = ReturnType<typeof repoPlugin>;

export type Viewer = 'guest' | 'admin' | 'contestant';

const ADMIN_PERMISSIONS = [
  'contest:assist',
  'contest:create',
  'contest:delete',
  'contest:export',
  'contest:manage',
  'contest:review_activity',
  'dlq:manage',
  'plugin:manage',
  'problem:create',
  'problem:delete',
  'problem:edit',
  'role:manage',
  'submission:rejudge',
  'submission:submit',
  'submission:view_all',
  'system:admin',
  'system:view',
  'user:manage',
];

const USERS = {
  admin: {
    id: 1,
    username: 'admin',
    display_name: 'Admin',
    roles: ['admin'],
    permissions: ADMIN_PERMISSIONS,
  },
  contestant: {
    id: 2,
    username: 'alice',
    display_name: 'Alice',
    roles: ['contestant'],
    permissions: ['submission:submit'],
  },
};

export const contest = (
  id: number,
  title: string,
  startMinutes: number,
  endMinutes: number,
  phase: 'upcoming' | 'running' | 'ended',
) => ({
  id,
  title,
  description: 'Practice round.',
  activate_time: at(-24 * 60),
  start_time: at(startMinutes),
  end_time: at(endMinutes),
  deactivate_time: null,
  is_public: true,
  submissions_visible: true,
  show_compile_output: true,
  show_participants_list: true,
  public_results: false,
  contest_type: CONTEST_TYPE,
  created_at: at(-48 * 60),
  updated_at: at(-48 * 60),
  phase,
  timeline: {
    ends_at: at(endMinutes),
    paused_since: null,
    closes_at: at(endMinutes),
  },
});

/** The contest as a list names it: without its description. */
export const listed = <T extends { description: string }>({
  description: _,
  ...row
}: T) => row;

export const RUNNING = contest(
  1,
  'Spring Training Contest 2026',
  -60,
  240,
  'running',
);
/** A running contest whose contest-type plugin an administrator disabled. */
const DISABLED = {
  ...contest(3, 'Disabled Format Contest', -60, 240, 'running'),
  plugin_outage: { state: 'disabled', plugin_id: CONTEST_TYPE },
};
const DISABLED_WITHHELD = {
  reason: 'plugin_outage',
  outage: DISABLED.plugin_outage,
};
const UPCOMING = contest(
  2,
  'Upcoming Qualifier',
  2 * 24 * 60,
  2 * 24 * 60 + 180,
  'upcoming',
);

const PROBLEM_TITLES = [
  'Sum of Two Integers',
  'Shortest Path on a Very Long Named Grid Problem',
  'Matrix',
];

/** The id that ends `url`'s path (`/api/v1/problems/2` to 2). */
const trailingId = (url: URL) => Number(/(\d+)$/.exec(url.pathname)![1]);

/** The id after `/<collection>/` in `url`'s path (`contests` of `/contests/3/me` to 3). */
const idIn = (url: URL, collection: string) =>
  Number(new RegExp(`/${collection}/(\\d+)`).exec(url.pathname)![1]);

/** The problem as a list names it. */
export const problemRow = (id: number) => ({
  id,
  title: PROBLEM_TITLES[id - 1],
  time_limit: 1000,
  memory_limit: 262144,
  problem_type: 'batch',
  checker_format: 'exact',
  default_contest_type: CONTEST_TYPE,
  show_test_details: false,
  is_public: true,
  created_at: at(-48 * 60),
  updated_at: at(-48 * 60),
});

export const problem = (id: number) => ({
  ...problemRow(id),
  content: '# Statement\n\nCompute $a+b$.\n\n```\n1 2\n```',
  submission_format: null,
  samples: [],
  closed_languages: [],
});

export const contestProblems = PROBLEM_TITLES.map((title, i) => ({
  contest_id: 1,
  problem_id: i + 1,
  problem_title: title,
  label: 'ABC'[i],
  position: i,
}));

export const submission = (id: number, userId: number, verdict: string) => ({
  id,
  contest_id: 1,
  contest_type: CONTEST_TYPE,
  problem_id: 1 + (id % 3),
  problem_title: PROBLEM_TITLES[id % 3],
  user_id: userId,
  username: userId === 1 ? 'admin' : 'alice',
  display_name: userId === 1 ? 'Admin' : 'Alice',
  language: 'cpp',
  status: 'Judged',
  verdict,
  score: verdict === 'Accepted' ? 100 : 0,
  time_used: 12,
  memory_used: 2048,
  judge_epoch: 1,
  target_worker_id: null,
  created_at: at(-id),
});

/** Contestants with seats, as the staff search names them. */
const SEATED = [
  ['team21', 'Binary Beans', 'A7', 'Example University', ['Alice Doe']],
  ['team35', 'Segment Trees', 'A71', 'Example University', ['Bob Roe']],
  ['team40', '清华大学一队', 'B2', '清华大学', ['王小明', '李雷']],
].map(([username, display_name, seat, organization, members], i) => ({
  id: 21 + i,
  username,
  display_name,
  room: 'Lab 1',
  seat,
  machine: `pc-${101 + i}`,
  organization,
  short_name: null,
  members,
}));

/** A submission of the disabled contest: its outcome is withheld. */
const WITHHELD_SUBMISSION = {
  ...submission(4, 2, 'Accepted'),
  contest_id: 3,
  status: null,
  verdict: null,
  score: null,
  time_used: null,
  memory_used: null,
  withheld: DISABLED_WITHHELD,
};

const SUBMISSIONS = [
  submission(3, 2, 'Accepted'),
  submission(2, 2, 'WrongAnswer'),
  submission(1, 2, 'TimeLimitExceeded'),
];

export const cursorPage = <T>(data: T[]) => ({
  data,
  pagination: {
    has_more: false,
    next_cursor: null,
    per_page: 20,
    total: null,
    total_pages: null,
  },
});

export const numberedPage = <T>(data: T[]) => ({
  data,
  pagination: { page: 1, per_page: 25, total: data.length, total_pages: 1 },
});

/**
 * A row of a submissions list as its own page reads it: the verdict and the
 * score come with the result, and the author is the username alone.
 */
export const opened = <
  T extends Record<
    'verdict' | 'score' | 'time_used' | 'memory_used' | 'display_name',
    unknown
  >,
>({
  verdict: _verdict,
  score: _score,
  time_used: _time,
  memory_used: _memory,
  display_name: _name,
  ...row
}: T) => row;

/** The one judgement of submission `submissionId`, judged and current. */
export const judgement = (id: number, submissionId: number) => ({
  id,
  submission_id: submissionId,
  version: 1,
  status: 'Judged',
  judge_epoch: 1,
  is_current: true,
  is_finalized: true,
  created_at: at(-1),
  test_case_results: [] as object[],
  config_issues: false,
});

/** A contestant as the roster of contest 1 names them. */
export const participant = (userId: number, username: string) => ({
  contest_id: 1,
  user_id: userId,
  username,
  display_name: username,
  is_deleted: false,
  registered_at: at(0),
  members: [] as string[],
});

const SUBMISSION_DETAIL = {
  ...opened(submission(1, 2, 'Accepted')),
  files: [{ filename: 'main.cpp', content: 'int main() { return 0; }\n' }],
  result: {
    verdict: 'Accepted',
    score: 100,
    time_used: 12,
    memory_used: 2048,
    compile_output: null,
    error_message: null,
    judged_at: at(-1),
    judgement_id: 1,
    test_case_results: [],
    test_case_pagination: { page: 1, per_page: 20, total: 0, total_pages: 0 },
  },
};

/** The withheld submission of the disabled contest, as its page reads it. */
const WITHHELD_DETAIL = {
  ...opened(submission(4, 2, 'Accepted')),
  contest_id: 3,
  status: null,
  withheld: DISABLED_WITHHELD,
  files: SUBMISSION_DETAIL.files,
  result: null,
};

/** A submission that failed to judge, with the operator's diagnostics. */
export const SYSTEM_ERROR_DETAIL = {
  ...opened(submission(5, 2, 'SystemError')),
  status: 'SystemError',
  files: [{ filename: 'main.cpp', content: 'int main() { return 0; }\n' }],
  result: {
    ...SUBMISSION_DETAIL.result,
    verdict: 'SystemError',
    score: 0,
    error_code: 'OPERATION_LOST',
    error_message: 'sandbox: cgroup memory controller unavailable',
  },
};

/** An error answer, in the server's error shape. */
export class ErrorReply {
  readonly status: number;
  readonly json: { code: string; message: string };
  constructor(status: number, json: { code: string; message: string }) {
    this.status = status;
    this.json = json;
  }
}

type Handler = (
  url: URL,
  viewer: Viewer,
  plugins: RepoPlugin[],
  translations: Record<string, Record<string, string>>,
  asked: Asked,
) => unknown;

/** One mocked API call: its method, its path pattern (after `/api/v1`), its answer. */
export type MockRoute = [string, RegExp, Handler];

// The contest's activity review: two contestants who shared an address, one
// of them also signed in from two places at once.
const ACTIVITY_PEOPLE = [
  {
    id: 2,
    username: 'alice',
    display_name: 'Alice',
    is_deleted: false,
    is_participant: true,
  },
  {
    id: 3,
    username: 'bob',
    display_name: 'Bob',
    is_deleted: false,
    is_participant: true,
  },
];

const ACTIVITY_FLAGS = [
  {
    kind: 'concurrent_addresses',
    addresses: ['10.0.0.5', '198.51.100.7'],
    from: at(-50),
    to: at(-40),
  },
  { kind: 'shared_address', address: '10.0.0.5', others: [3] },
];

/**
 * One page of `items` as a paged list endpoint answers it, from the request's
 * `page` and `per_page`.
 */
export function pageOf<T>(items: readonly T[], url: URL, perPage = 25) {
  const per_page = Number(url.searchParams.get('per_page') ?? perPage);
  const page = Number(url.searchParams.get('page') ?? 1);
  const total = items.length;
  return {
    data: items.slice((page - 1) * per_page, page * per_page),
    pagination: {
      page,
      per_page,
      total,
      total_pages: Math.max(1, Math.ceil(total / per_page)),
    },
  };
}

const ACTIVITY_TIMELINE = [
  {
    type: 'event',
    user_id: 2,
    id: 1,
    kind: 'signed_in',
    session_id: 1,
    via: 'password',
    client_addr: '10.0.0.5',
    user_agent:
      'Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0',
    at: at(-70),
  },
  {
    type: 'event',
    user_id: 2,
    id: 2,
    kind: 'signed_in',
    session_id: 2,
    via: 'device',
    client_addr: '198.51.100.7',
    user_agent: 'broccoli-cli/0.1.0',
    at: at(-50),
  },
  {
    type: 'submission',
    user_id: 2,
    id: 1,
    problem_id: 1,
    problem_label: 'A',
    problem_title: 'Apples',
    language: 'cpp',
    status: 'Judged',
    verdict: 'Accepted',
    score: null,
    client_addr: '198.51.100.7',
    session_id: 2,
    at: at(-45),
  },
  {
    type: 'question',
    user_id: 2,
    id: 1,
    excerpt: 'Is n at least 1?',
    at: at(-30),
  },
];

// A finished five-hour contest's report: a dozen problems, one with a long
// title, a plugin's own verdict and one submission still being judged.
const REPORT_PROBLEMS = [
  'Apples',
  'Bananas',
  'Cherries',
  'Dates on a very long and winding road through the orchard',
  'Elderberries',
  'Figs',
  'Grapes',
  'Huckleberries',
  'Ice plants',
  'Jackfruit',
  'Kiwis',
  'Limes',
].map((title, i) => {
  // Easy problems first, as a set usually runs.
  const tried = Math.max(4, 480 - i * 38);
  const solved = Math.round(tried * (0.92 - i * 0.075));
  const accepted = Math.max(0, solved);
  const wrong = Math.round(tried * 1.4);
  const outcomes = [
    { outcome: 'WrongAnswer', count: wrong },
    { outcome: 'Accepted', count: accepted },
    { outcome: 'TimeLimitExceeded', count: Math.round(wrong * 0.35) },
    { outcome: 'RuntimeError', count: Math.round(wrong * 0.12) },
    { outcome: 'CompilationError', count: Math.round(tried * 0.08) },
    { outcome: 'MemoryLimitExceeded', count: i % 3 === 0 ? 7 : 0 },
    { outcome: 'PartiallyCorrect', count: i === 6 ? 23 : 0 },
    { outcome: 'Pending', count: i === 11 ? 1 : 0 },
  ]
    .filter((o) => o.count > 0)
    .sort((a, b) => b.count - a.count);
  return {
    problem_id: i + 1,
    label: String.fromCharCode(65 + i),
    title,
    submissions: outcomes.reduce((n, o) => n + o.count, 0),
    attempted_users: tried,
    solved_users: solved,
    first_solve_ms: solved > 0 ? (6 + i * 17) * 60_000 + 31_000 : null,
    outcomes,
  };
});

/** The report of contest 1, over. */
export const REPORT = {
  contest_id: 1,
  title: 'Weekly Round',
  phase: 'ended',
  start_time: at(-360),
  end_time: at(-60),
  length_ms: 300 * 60_000,
  generated_at: at(0),
  participants: 512,
  disqualified: 2,
  submitters: 497,
  problems: REPORT_PROBLEMS,
  timeline: {
    bucket_ms: 5 * 60_000,
    buckets: Array.from({ length: 60 }, (_, i) => {
      // A rush at the start, a steady middle and a last-hour climb.
      const submissions = Math.round(
        40 + 90 * Math.exp(-i / 4) + 2.2 * Math.max(0, i - 36) ** 1.4,
      );
      return {
        start_ms: i * 5 * 60_000,
        submissions,
        accepted: Math.round(submissions * (0.18 + 0.12 * Math.sin(i))),
        pending: 0,
      };
    }),
  },
};

const REPORT_ROUTES: MockRoute[] = [
  [
    'POST',
    /^\/archives$/,
    () => ({
      id: 7,
      contests: [{ id: 1, title: 'Weekly Round' }],
      requested_by: null,
      includes_activity: false,
      status: 'queued',
      progress: { done: 0, total: 0 },
      file_name: null,
      size_bytes: null,
      warnings: [],
      error: null,
      created_at: at(0),
      started_at: null,
      finished_at: null,
    }),
  ],
  ['GET', /^\/contests\/1\/report$/, () => REPORT],
];

const ACTIVITY_ROUTES: MockRoute[] = [
  [
    'GET',
    /^\/contests\/1\/activity$/,
    () => ({
      contest_id: 1,
      window_from: at(-180),
      window_to: at(180),
      participant_count: 2,
      flagged_count: 1,
      flag_counts: {
        concurrent_addresses: 1,
        shared_address: 1,
        failed_sign_ins: 0,
        session_revoked: 0,
      },
      shared_address_count: 1,
      shared_network_count: 0,
      small_group_max: 4,
    }),
  ],
  [
    'GET',
    /^\/contests\/1\/activity\/flagged$/,
    (url) => ({
      ...pageOf([{ user_id: 2, flags: ACTIVITY_FLAGS }], url),
      people: ACTIVITY_PEOPLE,
    }),
  ],
  [
    'GET',
    /^\/contests\/1\/activity\/addresses$/,
    (url) => ({
      ...pageOf(
        url.searchParams.get('networks') === 'true'
          ? []
          : [
              {
                address: '10.0.0.5',
                user_ids: [2, 3],
                user_count: 2,
                shared_network: false,
              },
            ],
        url,
      ),
      people: ACTIVITY_PEOPLE,
    }),
  ],
  ['GET', /^\/contests\/1\/activity\/search$/, () => ACTIVITY_PEOPLE],
  [
    'GET',
    /^\/contests\/1\/participants\/(\d+)\/disqualification$/,
    (url) => {
      const id = Number(url.pathname.split('/').at(-2));
      const who = ACTIVITY_PEOPLE.find((p) => p.id === id);
      return {
        user_id: id,
        username: who?.username ?? '',
        display_name: who?.display_name ?? '',
        disqualification: null,
      };
    },
  ],
  [
    'GET',
    /^\/contests\/1\/activity\/timeline$/,
    (url) => ({
      ...pageOf(ACTIVITY_TIMELINE, url, 100),
      previous_at: null,
      focus_index: null,
    }),
  ],
  [
    'GET',
    /^\/contests\/1\/activity\/overlap$/,
    () => ({ addresses: ['10.0.0.5'], solves: [] }),
  ],
  [
    'GET',
    /^\/contests\/1\/activity\/2$/,
    () => ({
      contest_id: 1,
      user: ACTIVITY_PEOPLE[0],
      window_from: at(-180),
      window_to: at(180),
      flags: ACTIVITY_FLAGS,
      people: [ACTIVITY_PEOPLE[1]],
      devices: [
        {
          number: 1,
          session_id: 1,
          via: 'password',
          user_agent:
            'Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0',
          signed_in_at: at(-70),
          ended_at: null,
          ended_how: null,
          addresses: ['10.0.0.5'],
          submissions: 0,
        },
        {
          number: 2,
          session_id: 2,
          via: 'device',
          user_agent: 'broccoli-cli/0.1.0',
          signed_in_at: at(-50),
          ended_at: null,
          ended_how: null,
          addresses: ['198.51.100.7'],
          submissions: 1,
        },
      ],
    }),
  ],
];

/**
 * The mock routes plugin `id` answers its own API calls with, from its
 * `frontend/e2e/routes.ts` (`export const ROUTES: MockRoute[]`), if it has
 * one: serving a plugin serves its API too.
 */
async function pluginRoutesOf(id: string): Promise<MockRoute[]> {
  const file = join(REPO, 'plugins', id, 'frontend/e2e/routes.ts');
  if (!existsSync(file)) return [];
  const module = (await import(pathToFileURL(file).href)) as {
    ROUTES: MockRoute[];
  };
  return module.ROUTES;
}

/** Every plugin of this repository that has a frontend (`[web]`). */
export function frontendPlugins(): string[] {
  return readdirSync(join(REPO, 'plugins')).filter((dir) => {
    const path = `plugins/${dir}/plugin.toml`;
    return existsSync(join(REPO, path)) && 'web' in readToml(path);
  });
}

/**
 * `body` with every string that is the stand-in contest type
 * (`CONTEST_TYPE`) replaced by `contestType`.
 */
function retyped(body: unknown, contestType: string): unknown {
  if (body === CONTEST_TYPE) return contestType;
  if (Array.isArray(body))
    return body.map((item) => retyped(item, contestType));
  if (body && typeof body === 'object') {
    return Object.fromEntries(
      Object.entries(body).map(([key, value]) => [
        key,
        retyped(value, contestType),
      ]),
    );
  }
  return body;
}

/** Answers for the plugins of this repository that the browser suite serves. */
/** The live workers `GET /admin/system/workers` pages. */
export const SYSTEM_WORKERS = [
  // A live worker that lacks a platform tool: the fleet takes no work.
  {
    id: 'lab-pc-07',
    started_at: '2025-10-01T14:00:00Z',
    last_seen: '2025-10-01T14:30:00Z',
    seconds_since_last_seen: 1,
    in_flight: 0,
    max_concurrency: 1,
    fairness_mode: 'pinned',
    sandbox_backend: 'isolate',
    version: '0.1.0',
    hostname: 'lab-pc-07',
    ip_addresses: ['192.168.1.17'],
    os: 'linux',
    arch: 'x86_64',
    cpu_count: 8,
    pid: 4242,
    missing_platform_tools: ['broccoli-compare'],
    accepting_work: false,
  },
];

/** The message queue streams `GET /admin/system/queues` pages. */
export const SYSTEM_QUEUES = [
  {
    name: 'operation_tasks',
    depth: 0,
    breakdown: { unread: 0, pending: 0 },
  },
  {
    name: 'operation_tasks:reply:server-8f3a2c1d9e7b4a6f',
    depth: 0,
    breakdown: { unread: 0, pending: 0 },
  },
];

/** What `GET /admin/system/overview` answers. */
export const SYSTEM_OVERVIEW = {
  queue_state: 'reachable',
  workers_live: 1,
  workers_accepting: 0,
  in_flight: 0,
  workers_stale: false,
  incompatible_workers: [],
  intake: 'none_accepting',
  servers: [{ server_id: 'server-8f3a2c1d9e7b4a6f', ready: true, missing: [] }],
  servers_mixed: false,
  submissions_in_progress: 0,
  submissions_queued: 3,
  submissions_held: 0,
  submissions_parked: 0,
  dlq_unresolved_count: 0,
  judging: {
    window_minutes: 5,
    error_window_minutes: 15,
    judged: 0,
    submitted: 3,
    latency_p50_secs: null,
    latency_p95_secs: null,
    latency_max_secs: null,
    oldest_waiting_secs: 95,
    system_errors: [],
    trend: [],
  },
  holds: [],
  offline_workers: 0,
  client_issues: {
    window_minutes: 15,
    users: 0,
    kinds: [],
    open_reports: 0,
  },
  alerts: [{ kind: 'none_accepting', severity: 'critical', topic: 'system' }],
};

/**
 * A page of `rows` as the system lists answer it: the rows whose `fields`
 * contain `?search` (ignoring case), `?page` of `?per_page` at a time.
 */
export function systemPage<T extends Record<string, unknown>>(
  url: URL,
  rows: readonly T[],
  fields: (keyof T)[],
): { rows: T[]; pagination: Record<string, number> } {
  const page = Math.max(1, Number(url.searchParams.get('page') ?? 1));
  const perPage = Number(url.searchParams.get('per_page') ?? 20);
  const search = (url.searchParams.get('search') ?? '').toLowerCase();
  const found = rows.filter((row) =>
    fields.some((field) =>
      JSON.stringify(row[field] ?? '')
        .toLowerCase()
        .includes(search),
    ),
  );
  return {
    rows: found.slice((page - 1) * perPage, page * perPage),
    pagination: {
      page,
      per_page: perPage,
      total: found.length,
      total_pages: Math.ceil(found.length / perPage),
    },
  };
}

/** `GET /admin/system/workers` answering a page of `workers`. */
export function workersReply(url: URL, workers = SYSTEM_WORKERS) {
  const { rows, pagination } = systemPage(url, workers, [
    'id',
    'hostname',
    'ip_addresses',
    'version',
  ]);
  return {
    queue_state: 'reachable',
    workers: rows,
    pagination,
    workers_stale: false,
    incompatible_workers: [],
  };
}

/** Unresolved dead letters by the kind of message: none. */
export const NO_DEAD_LETTERS = {
  operation_task: 0,
  stuck_submission: 0,
  stuck_submission_judgement: 0,
  stuck_code_run: 0,
  hook_event: 0,
};

/** `METHOD path-pattern` to the body answered. */
const ROUTES: [string, RegExp, Handler][] = [
  ['GET', /^\/i18n\/locales$/, () => ['en', 'zh-CN']],
  // No scope has switched a plugin on or off unless a test says so.
  [
    'GET',
    /^\/admin\/plugins\/[\w-]+\/enablement$|\/enablement\/[\w-]+$/,
    (url) => {
      const parts = url.pathname.split('/');
      const at = parts.indexOf('enablement');
      return {
        plugin_id: parts[at + 1] ?? parts[at - 1],
        enabled: null,
      };
    },
  ],
  [
    'GET',
    /^\/i18n\/translations\/([\w-]+)$/,
    (url, _, plugins, translations) => {
      const locale = url.pathname.split('/').at(-1) ?? 'en';
      return Object.assign(
        locale === 'zh-CN' ? { ...ZH_CN } : {},
        ...plugins.map((plugin) => plugin.translations[locale] ?? {}),
        translations[locale] ?? {},
      );
    },
  ],
  [
    'GET',
    /^\/plugins\/active$/,
    (_, __, plugins) => plugins.map((plugin) => plugin.active),
  ],
  ['GET', /^\/plugins\/registries$/, () => registries],
  // No plugin reads problem packages unless a test serves one.
  ['GET', /^\/problem-packages\/formats$/, () => ({ formats: [] })],
  [
    'GET',
    /^\/contests$/,
    (_, viewer) =>
      numberedPage(viewer === 'guest' ? [] : [UPCOMING, RUNNING].map(listed)),
  ],
  // Reading a contest takes signing in.
  [
    'GET',
    /^\/contests\/1$/,
    (_, viewer) =>
      viewer === 'guest'
        ? new ErrorReply(401, { code: 'TOKEN_MISSING', message: '' })
        : RUNNING,
  ],
  // Contest 1 publishes its results: anyone reads it as a spectator, without
  // what it tells its contestants.
  [
    'GET',
    /^\/contests\/1\/spectate$/,
    () => ({ ...RUNNING, description: '', public_results: true }),
  ],
  ['GET', /^\/contests\/2$/, () => UPCOMING],
  ['GET', /^\/contests\/3$/, () => DISABLED],
  [
    'GET',
    /^\/contests\/3\/problems$/,
    () => [
      {
        contest_id: 3,
        problem_id: 1,
        problem_title: null,
        label: 'A',
        position: 0,
        withheld: DISABLED_WITHHELD,
      },
    ],
  ],
  [
    'GET',
    /^\/contests\/3\/problems\/1$/,
    () =>
      new ErrorReply(503, {
        code: 'PLUGIN_DISABLED',
        message: `The plugin '${CONTEST_TYPE}' is disabled`,
      }),
  ],
  [
    'GET',
    /^\/contests\/3\/submissions$/,
    () => cursorPage([WITHHELD_SUBMISSION]),
  ],
  [
    'GET',
    /^\/contests\/(\d+)\/me$/,
    (url) => ({
      contest_id: idIn(url, 'contests'),
      user_id: 2,
      is_registered: true,
      registered_at: at(-24 * 60),
      start_offset_seconds: 0,
    }),
  ],
  ['GET', /^\/contests\/\d+\/config$/, () => []],
  ['GET', /^\/contests\/1\/problems$/, () => contestProblems],
  [
    'GET',
    /^\/contests\/\d+\/attendance$/,
    () => ({
      since: at(-120),
      participants: 40,
      absent_count: 2,
      absent: [
        {
          user_id: 21,
          username: 'team21',
          display_name: 'Binary Beans',
          room: 'Lab 1',
          seat: 'A7',
        },
        {
          user_id: 34,
          username: 'team34',
          display_name: 'team34',
          room: 'Lab 2',
          seat: 'C3',
        },
      ],
    }),
  ],
  [
    'GET',
    /^\/contests\/1\/problems\/(\d+)$/,
    (url) => problem(trailingId(url)),
  ],
  ['GET', /^\/contests\/1\/submissions$/, () => cursorPage(SUBMISSIONS)],
  [
    'GET',
    /^\/contests\/1\/submissions\/progress$/,
    () => [
      { problem_id: 1, progress: 'solved' },
      { problem_id: 2, progress: 'tried' },
    ],
  ],
  ['GET', /^\/contests\/\d+\/submissions\/progress$/, () => []],
  ['GET', /^\/contests\/\d+\/participants$/, () => []],
  ['GET', /^\/contests\/\d+\/clarifications$/, () => ({ data: [] })],
  [
    'GET',
    /^\/contests\/\d+\/clarifications\/judges$/,
    () => ({
      problems: [],
      candidates: [{ user_id: 1, username: 'admin', display_name: 'Admin' }],
      mine: [],
      can_assign: true,
    }),
  ],
  [
    'GET',
    /^\/contests\/1\/attachments$/,
    () => ({
      attachments: [
        {
          id: '01936f0e-1234-7abc-8000-0000000000c1',
          path: 'statements.pdf',
          filename: 'statements.pdf',
          content_type: 'application/pdf',
          size: 482_133,
          content_hash: 'c1',
          created_at: at(-60),
        },
      ],
      total: 1,
    }),
  ],
  [
    'GET',
    /^\/contests\/\d+\/attachments$/,
    () => ({ attachments: [], total: 0 }),
  ],
  ...ACTIVITY_ROUTES,
  ...REPORT_ROUTES,
  [
    'GET',
    /^\/contests\/\d+\/readiness$/,
    (url) => ({
      contest_id: idIn(url, 'contests'),
      ready: true,
      issues: [],
      config_issues: [],
      problems: [],
    }),
  ],
  [
    'GET',
    /^\/problems\/\d+\/readiness$/,
    (url) => ({
      problem_id: idIn(url, 'problems'),
      title: 'A + B',
      ready: true,
      issues: [],
      config_issues: [],
    }),
  ],
  ['GET', /^\/problems$/, () => numberedPage([3, 2, 1].map(problemRow))],
  ['GET', /^\/problems\/(\d+)$/, (url) => problem(trailingId(url))],
  ['GET', /^\/submissions$/, () => cursorPage(SUBMISSIONS)],
  ['GET', /^\/submissions\/1$/, () => SUBMISSION_DETAIL],
  ['GET', /^\/submissions\/1\/judgements$/, () => []],
  ['GET', /^\/submissions\/5$/, () => SYSTEM_ERROR_DETAIL],
  ['GET', /^\/submissions\/5\/judgements$/, () => []],
  ['GET', /^\/submissions\/4$/, () => WITHHELD_DETAIL],
  ['GET', /^\/submissions\/4\/judgements$/, () => []],
  [
    'GET',
    /^\/submissions\/\d+\/judgements\/(\d+)$/,
    (url) => judgement(trailingId(url), idIn(url, 'submissions')),
  ],
  ['GET', /^\/admin\/system\/overview$/, () => SYSTEM_OVERVIEW],
  ['GET', /^\/admin\/system\/workers$/, (url) => workersReply(url)],
  [
    'GET',
    /^\/admin\/system\/queues$/,
    (url) => {
      const { rows, pagination } = systemPage(url, SYSTEM_QUEUES, ['name']);
      return { queues: rows, pagination };
    },
  ],
  [
    'GET',
    /^\/admin\/system\/client-issues$/,
    () => ({
      issues: [],
      kinds: [],
      pagination: { page: 1, per_page: 50, total: 0, total_pages: 0 },
    }),
  ],
  [
    'GET',
    /^\/admin\/system\/system-errors$/,
    () => ({
      errors: [],
      codes: [],
      pagination: { page: 1, per_page: 50, total: 0, total_pages: 0 },
    }),
  ],
  [
    'GET',
    /^\/admin\/system\/fleet$/,
    () => ({
      entries: SYSTEM_WORKERS.map((live) => ({
        id: live.id,
        state: 'refusing',
        hostname: live.hostname,
        ip_addresses: live.ip_addresses,
        seconds_since_last_seen: live.seconds_since_last_seen,
        live,
      })),
      counts: { offline: 0, refusing: 1, stale: 0, busy: 0, idle: 0 },
      pagination: { page: 1, per_page: 50, total: 1, total_pages: 1 },
    }),
  ],
  ['POST', /^\/telemetry\/issues$/, () => ({})],
  [
    'GET',
    /^\/admin\/plugins$/,
    () => [
      plugin,
      { ...plugin, id: CONTEST_TYPE, name: CONTEST_TYPE, config_schemas: [] },
    ],
  ],
  [
    'GET',
    /^\/admin\/plugins\/upload$/,
    () => ({ enabled: true, max_archive_bytes: 268435456 }),
  ],
  ['GET', /^\/roles$/, () => ['admin', 'contestant', 'problem_setter']],
  [
    'GET',
    /^\/users$/,
    (url) => {
      const search = url.searchParams.get('search')?.toLowerCase() ?? '';
      const role = url.searchParams.get('role');
      const named = url.searchParams.get('usernames')?.toLowerCase().split(',');
      const rows = Object.values(USERS)
        .filter(
          (u) =>
            (!search ||
              u.username.toLowerCase().includes(search) ||
              u.display_name.toLowerCase().includes(search)) &&
            (!role || u.roles.includes(role)) &&
            (!named || named.includes(u.username.toLowerCase())),
        )
        .map(({ id, username, display_name, roles }) => ({
          id,
          username,
          display_name,
          roles,
          // Alice came from a bundle without her password.
          has_password: id !== USERS.contestant.id,
          created_at: at(-48 * 60),
        }));
      return numberedPage(rows);
    },
  ],
  [
    'GET',
    /^\/search\/index$/,
    (url) => ({
      contests: [
        { id: 1, title: RUNNING.title },
        { id: 2, title: UPCOMING.title },
      ],
      problems: contestProblems.map((p) => ({
        id: p.problem_id,
        title: p.problem_title,
      })),
      contest_problems: [
        { contest_id: 2, problem_id: 3, label: 'B', title: 'Matrix' },
      ],
      users: Object.values(USERS).map(({ id, username, display_name }) => ({
        id,
        username,
        display_name,
      })),
      contestants: url.searchParams.has('contest_id') ? SEATED : [],
      truncated: false,
    }),
  ],
  [
    'GET',
    /^\/users\/lookup$/,
    (url) => {
      const search = (url.searchParams.get('search') ?? '')
        .toLowerCase()
        .replace(/^#/, '');
      return Object.values(USERS)
        .filter(
          (u) =>
            u.username.toLowerCase().includes(search) ||
            u.display_name.toLowerCase().includes(search) ||
            String(u.id) === search,
        )
        .map(({ id, username, display_name }) => ({
          id,
          username,
          display_name,
        }));
    },
  ],
  [
    'GET',
    /^\/dlq\/stats$/,
    () => ({
      total_unresolved: 0,
      total_resolved: 0,
      unresolved_by_message_type: NO_DEAD_LETTERS,
      unresolved_by_error_code: {},
    }),
  ],
  ['GET', /^\/dlq$/, () => numberedPage([])],
];

/** The seed every page's `Math.random` starts from. */
export const RANDOM_SEED = 0x2f6b_1a3d;

/**
 * Replaces the page's `Math.random` with a generator seeded by `seed`
 * (mulberry32), so what the app draws by chance (a backoff's spread, a
 * generated id) is the same on every run and a test never passes or fails
 * by luck. Runs in the page, so it closes over nothing.
 */
function seedRandom(seed: number) {
  let state = seed >>> 0;
  Math.random = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export interface MockOptions {
  /**
   * Plugins of this repository to serve: their built frontends, and their
   * own API calls answered by their `frontend/e2e/routes.ts`.
   */
  plugins?: string[];
  /** More answers, ahead of every other: a check's own variations. */
  pluginRoutes?: MockRoute[];
  /**
   * The contest type every contest, problem and submission has, in place of
   * the stand-in `CONTEST_TYPE`: a plugin's checks name their own.
   */
  contestType?: string;
  /**
   * Strings a stand-in plugin's pack adds, by locale (`plugin.<id>.name`):
   * a plugin named in its users' language without serving a real one.
   */
  translations?: Record<string, Record<string, string>>;
  /** Whether self-registration is open (default true). */
  registrationOpen?: boolean;
  /**
   * Whether each answer's `Date` header reads the page's clock, for a check
   * that moves the clock forward: by default every answer is dated `NOW`,
   * which pins the app's estimate of the server's clock to `NOW` however far
   * the page's clock runs.
   */
  dateFollowsClock?: boolean;
}

/**
 * Answers the app's API calls for `viewer` (signed in through the session
 * hint and the refresh cookie the mock pretends to hold), on a server whose
 * self-registration is open unless `registrationOpen` is false. Returns the
 * calls nothing answered. Every mocked answer, a check's own included, is
 * held to what the server answers (`answers.ts`).
 */
export async function mockApi(
  page: Page,
  viewer: Viewer,
  {
    plugins: ids = [],
    pluginRoutes = [],
    contestType = CONTEST_TYPE,
    translations = {},
    registrationOpen = true,
    dateFollowsClock = false,
  }: MockOptions = {},
): Promise<string[]> {
  checkAnswers(page);
  const unanswered: string[] = [];
  const plugins = ids.map(repoPlugin);
  for (const plugin of plugins) {
    await page.route(`**/assets/${plugin.id}/**`, (route) => {
      const file = new URL(route.request().url()).pathname.slice(
        `/assets/${plugin.id}/`.length,
      );
      return route.fulfill({ path: join(plugin.root, file) });
    });
  }
  const routes = [
    ...pluginRoutes,
    ...(await Promise.all(ids.map(pluginRoutesOf))).flat(),
    ...ROUTES,
  ];
  await page.clock.setFixedTime(NOW);
  await page.addInitScript(seedRandom, RANDOM_SEED);
  if (viewer !== 'guest') {
    await page.addInitScript(
      (id) => localStorage.setItem('broccoli_session_user', String(id)),
      USERS[viewer].id,
    );
  }
  await page.route('**/api/v1/**', async (route: Route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname.replace(/^\/api\/v1/, '');
    const dated = dateFollowsClock
      ? await page.evaluate(() => Date.now()).catch(() => NOW)
      : NOW;
    const headers = { ...API_HEADERS, date: new Date(dated).toUTCString() };
    if (request.method() === 'POST' && path === '/auth/refresh') {
      if (viewer === 'guest') {
        return route.fulfill({
          status: 401,
          headers,
          json: { code: 'TOKEN_MISSING', message: '' },
        });
      }
      return route.fulfill({
        headers,
        json: { token: 'e2e', expires_in: 300, ...USERS[viewer] },
      });
    }
    if (
      request.method() === 'GET' &&
      /^\/(contests\/\d+\/)?events$/.test(path)
    ) {
      // The mock holds no stream open, so it answers as a server with live
      // updates off does: pages poll, and ask again after Retry-After.
      return route.fulfill({
        status: 503,
        headers: { ...headers, 'retry-after': '600' },
        json: { code: 'LIVE_UPDATES_OFF', message: 'Live updates are off' },
      });
    }
    if (request.method() === 'GET' && path === '/auth/registration') {
      return route.fulfill({ headers, json: { open: registrationOpen } });
    }
    const match = routes.find(
      ([method, pattern]) => method === request.method() && pattern.test(path),
    );
    if (!match) {
      unanswered.push(`${request.method()} ${path}`);
      return route.fulfill({
        status: 404,
        headers,
        json: { code: 'NOT_FOUND', message: path },
      });
    }
    const body = await match[2](
      url,
      viewer,
      plugins,
      translations,
      askedBy(request, dated),
    );
    if (body instanceof ErrorReply) {
      return route.fulfill({ status: body.status, headers, json: body.json });
    }
    return route.fulfill({
      status: successStatus(request.method(), path),
      headers,
      json: retyped(body, contestType),
    });
  });
  return unanswered;
}

/**
 * Moves the page's clock forward `totalMs`, `stepMs` at a time, letting every
 * request the page sends answer before the next step. A poll whose answer is
 * still on its way when its next turn comes skips that turn, so a single jump
 * would count fewer asks the busier the machine is; stepping like this counts
 * the same asks on every run.
 */
export async function runClockSettled(
  page: Page,
  totalMs: number,
  stepMs = 5_000,
): Promise<void> {
  const inFlight = new Set<Request>();
  const start = (request: Request) => inFlight.add(request);
  const end = (request: Request) => inFlight.delete(request);
  page.on('request', start);
  page.on('requestfinished', end);
  page.on('requestfailed', end);
  try {
    for (let ran = 0; ran < totalMs; ran += stepMs) {
      await page.clock.runFor(Math.min(stepMs, totalMs - ran));
      await expect.poll(() => inFlight.size).toBe(0);
    }
  } finally {
    page.off('request', start);
    page.off('requestfinished', end);
    page.off('requestfailed', end);
  }
}

/**
 * Moves the page's clock forward `stepMs` at a time until `expectation`
 * holds. A retry the page schedules runs on that clock, and its answer
 * arrives only after the step that fired it, so a single jump can leave the
 * page behind; stepping until the state shows lets the page catch up between
 * steps, whatever the machine's load.
 */
export async function runClockUntil(
  page: Page,
  expectation: () => Promise<void>,
  { stepMs = 16_000, steps = 30 }: { stepMs?: number; steps?: number } = {},
): Promise<void> {
  for (let step = 0; ; step += 1) {
    try {
      await expectation();
      return;
    } catch (error) {
      if (step >= steps) throw error;
    }
    await page.clock.runFor(stepMs);
  }
}

/**
 * Opens a list's filters where they fold away behind the Filters button (a
 * phone); where they are always shown it does nothing.
 */
export async function openFilters(page: Page) {
  // The filters fold away below Tailwind's `sm` breakpoint.
  if ((page.viewportSize()?.width ?? 1024) >= 640) return;
  const toggle = page.getByRole('button', { name: 'Filters', exact: true });
  await expect(toggle.first()).toBeVisible();
  if ((await toggle.first().getAttribute('aria-expanded')) !== 'true') {
    await toggle.first().click();
  }
}

/** Open the staff search by its button, which a phone keeps in its menu. */
export async function openStaffSearch(page: Page) {
  const search = page.getByRole('button', { name: 'Search' });
  const menu = page.getByRole('button', { name: 'Toggle sidebar' });
  // Under this width the app draws the sidebar as a drawer (`use-mobile`).
  if (page.viewportSize()!.width < 768) await menu.click();
  await search.click();
}
