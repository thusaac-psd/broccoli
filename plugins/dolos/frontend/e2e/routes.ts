// The dolos plugin's API as the browser checks see it: `mockApi` answers
// with these whenever it serves the plugin.
import { type MockRoute, NOW } from '../../../../packages/web/e2e/api';
import type {
  Added,
  Attempt,
  Cluster,
  Data,
  Flagged,
  Fragment,
  HabitPage,
  Likeness,
  MatchDetail,
  MatchRow,
  Overview,
  Page,
  PairDetail,
  PairRow,
  Passage,
  Queued,
  ReferenceBrief,
  ReferenceRow,
  ReferenceSource,
  Review,
  SharedUser,
  Updated,
} from '../src/contract.gen';

const HOUR_AGO = new Date(NOW - 3_600_000).toISOString();

const BASE = '/p/dolos/api/plugins/dolos/contests/1';

// Unmatched code after the match, so the compare view folds it.
const LONG_TAIL = Array.from(
  { length: 30 },
  (_, i) => `int helper${i}(int x) { return x * ${i + 2}; }`,
).join('\n');

const SOURCE_A = `#include <bits/stdc++.h>
using namespace std;
int main() {
    int n; cin >> n;
    vector<long long> a(n);
    for (auto &x : a) cin >> x;
    long long best = 0, sum = 0;
    for (int i = 0; i < n; i++) {
        sum += a[i];
        best = max(best, sum);
        if (sum < 0) sum = 0;
    }
    cout << best << endl;
}`;

const SOURCE_B = `#include <bits/stdc++.h>
using namespace std;
// my solution
int main()
{
    int count;
    cin >> count;
    vector<long long> values(count);
    for (auto &v : values) cin >> v;
    long long answer = 0, running = 0;
    for (int j = 0; j < count; j++)
    {
        running += values[j];
        answer = max(answer, running);
        if (running < 0) running = 0;
    }
    cout << answer << endl;
}
${LONG_TAIL}`;

// A pair written to defeat a reader: each program on one line, one behind
// macros. Only the formatted views make them readable side by side.
const SOURCE_PACKED = [
  '#include<bits/stdc++.h>',
  '#define F(i,a,b) for(int i=(a);i<(b);++i)',
  '#define pb push_back',
  'using namespace std;int n,m;vector<pair<int,int>>g[100005];long long d[100005];int main(){cin>>n>>m;F(i,0,m){int u,v,w;cin>>u>>v>>w;g[u].pb({v,w});g[v].pb({u,w});}F(i,1,n+1)d[i]=LLONG_MAX;d[1]=0;priority_queue<pair<long long,int>,vector<pair<long long,int>>,greater<>>q;q.push({0,1});while(!q.empty()){auto[du,u]=q.top();q.pop();if(du>d[u])continue;for(auto[v,w]:g[u])if(d[u]+w<d[v]){d[v]=d[u]+w;q.push({d[v],v});}}F(i,1,n+1)cout<<d[i]<<" \\n"[i==n];}',
].join('\n');

const SOURCE_ONE_LINE =
  '#include<bits/stdc++.h>\nusing namespace std;int N,M;vector<pair<int,int>>adj[100005];long long dist[100005];int main(){cin>>N>>M;for(int e=0;e<M;e++){int a,b,c;cin>>a>>b>>c;adj[a].push_back({b,c});adj[b].push_back({a,c});}for(int i=1;i<=N;i++)dist[i]=LLONG_MAX;dist[1]=0;priority_queue<pair<long long,int>,vector<pair<long long,int>>,greater<>>pq;pq.push({0,1});while(!pq.empty()){auto[du,u]=pq.top();pq.pop();if(du>dist[u])continue;for(auto[v,w]:adj[u])if(dist[u]+w<dist[v]){dist[v]=dist[u]+w;pq.push({dist[v],v});}}for(int i=1;i<=N;i++)cout<<dist[i]<<" \\n"[i==N];}';

/** The span of `from..=to` (both inclusive text) in `source`, as the engine reports it. */
function span(
  source: string,
  from: string,
  to: string,
): [number, number, number, number] {
  const at = (offset: number): [number, number] => {
    const before = source.slice(0, offset).split('\n');
    return [before.length - 1, before[before.length - 1].length];
  };
  const start = source.indexOf(from);
  const end = source.indexOf(to, start) + to.length - 1;
  return [...at(start), ...at(end)];
}

const PACKED_FRAGMENTS: Fragment[] = [
  {
    left: [4, 4],
    right: [2, 2],
    left_span: span(SOURCE_PACKED, 'priority_queue', 'v});}}'),
    right_span: span(SOURCE_ONE_LINE, 'priority_queue', 'v});}}'),
    length: 30,
  },
  {
    left: [4, 4],
    right: [2, 2],
    left_span: span(SOURCE_PACKED, '{int u,v,w;', 'u,w});}'),
    right_span: span(SOURCE_ONE_LINE, '{int a,b,c;', 'a,c});}'),
    length: 12,
  },
];

const SOURCE_LONG = Array.from(
  { length: 70 },
  (_, i) => `int step${i + 1} = ${i + 1};`,
).join('\n');

const pair = (
  id: number,
  left: [number, string, string],
  right: [number, string, string],
  similarity: number,
  review: Review,
  label = 'A',
): PairRow => ({
  id,
  problem_id: label === 'A' ? 1 : 2,
  label,
  title: label === 'A' ? 'Maximum subarray' : 'Shortest path',
  grammar: 'cpp',
  reviewed_left: id === 2 ? 12 : null,
  reviewed_right: id === 2 ? 17 : null,
  versions_changed: id === 2,
  left_disqualified: false,
  right_disqualified: false,
  left_submission: id * 10,
  right_submission: id * 10 + 1,
  left_user: left[0],
  right_user: right[0],
  left_username: left[1],
  left_display_name: left[2],
  right_username: right[1],
  right_display_name: right[2],
  similarity,
  longest: Math.round(similarity * 40),
  overlap: Math.round(similarity * 55),
  review,
  note: '',
});

export const PAIRS = [
  pair(1, [2, 'alice', 'Alice Wang'], [3, 'bob', 'Bob Li'], 0.97, 'unreviewed'),
  pair(2, [3, 'bob', 'Bob Li'], [4, 'carol', 'Carol Chen'], 0.91, 'unreviewed'),
  pair(
    3,
    [5, 'dave', 'Dave Zhao'],
    [6, 'erin', 'Erin Liu'],
    0.84,
    'confirmed',
    'B',
  ),
  pair(
    4,
    [2, 'alice', 'Alice Wang'],
    [7, 'frank', 'Frank Sun'],
    0.78,
    'dismissed',
  ),
];

const group = (
  problemId: number,
  label: string,
  title: string,
  firstUser: number,
  size: number,
): Cluster => ({
  problem_id: problemId,
  label,
  title,
  members: Array.from({ length: size }, (_, i) => ({
    user_id: firstUser + i,
    username: `team${firstUser + i}`,
    display_name: `Team ${firstUser + i}`,
    submission_id: (firstUser + i) * 10,
  })),
  pair_ids: Array.from({ length: size - 1 }, (_, i) => 1000 + firstUser + i),
  max_similarity: 0.88,
  mean_similarity: 0.8,
});

const SOURCE_AI = `#include <bits/stdc++.h>
using namespace std;

int main() {
    ios::sync_with_stdio(false);
    cin.tie(nullptr);
    int n;
    cin >> n;
    vector<long long> a(n);
    for (auto &x : a) cin >> x;
    long long best = LLONG_MIN, cur = 0;
    for (int i = 0; i < n; i++) {
        cur = max(a[i], cur + a[i]);
        best = max(best, cur);
    }
    cout << best << "\\n";
    return 0;
}`;

const match = (
  id: number,
  user: [number, string, string],
  reference: string,
  similarity: number,
  review: Review,
  label = 'A',
): MatchRow => ({
  id,
  problem_id: label === 'A' ? 1 : 2,
  label,
  title: label === 'A' ? 'Maximum subarray' : 'Shortest path',
  grammar: 'cpp',
  submission_id: id * 10,
  user_id: user[0],
  username: user[1],
  display_name: user[2],
  disqualified: false,
  reference_id: id + 100,
  reference_revision: 2,
  best: true,
  versions: id === 1 ? 3 : 1,
  reviewed_submission_id: id === 2 ? 19 : null,
  reviewed_reference_id: id === 2 ? 102 : null,
  reviewed_revision: id === 2 ? 1 : null,
  versions_changed: id === 2,
  reference_label: reference,
  reference_language: 'cpp',
  submission_share: similarity,
  reference_share: 0.55,
  similarity,
  longest: Math.round(similarity * 40),
  overlap: Math.round(similarity * 55),
  review,
  note: '',
});

/** Submissions flagged by their coding habits. */
export const HABITS: Flagged[] = [
  {
    problem_id: 1,
    label: 'A',
    title: 'Maximum Subarray',
    user_id: 8,
    username: 'grace',
    display_name: 'Grace Wu',
    disqualified: false,
    submission_id: 17,
    score: 11.4,
    note: null,
    stripped_from: null,
    marker: null,
    structure: null,
    versions: 3,
    problems: 2,
    match_id: 1,
    reference_similarity: 0.87,
    review: 'unreviewed',
    review_note: '',
    review_changed: false,
    reasons: [
      { habit: 'guarded_read', shown: true },
      { habit: 'reserve', shown: true },
      { habit: 'tie_nullptr', shown: true },
      { habit: 'global_array', shown: false },
      { habit: 'commented_code', shown: false },
      { habit: 'tie_zero', shown: false },
    ],
  },
  {
    problem_id: 2,
    label: 'B',
    title: 'A Problem With A Rather Long Title That Does Not Fit',
    user_id: 8,
    username: 'grace',
    display_name: 'Grace Wu',
    disqualified: false,
    submission_id: 23,
    score: 9.2,
    note: null,
    stripped_from: null,
    marker: null,
    structure: {
      submission_id: 21,
      score: 7.4,
      reference_id: 3,
      reference_label: 'claude-opus-5-5 #2',
      alike: 0.62,
    },
    versions: 1,
    problems: 2,
    match_id: null,
    reference_similarity: null,
    review: 'unreviewed',
    review_note: '',
    review_changed: false,
    reasons: [
      { habit: 'static_cast', shown: true },
      { habit: 'sentence_comment', shown: true },
      { habit: 'int_long_long', shown: false },
      { habit: 'global_array', shown: false },
    ],
  },
  {
    problem_id: 1,
    label: 'A',
    title: 'Maximum Subarray',
    user_id: 9,
    username: 'heidi',
    display_name: 'Heidi Xu',
    disqualified: false,
    submission_id: 19,
    score: 8.1,
    note: null,
    stripped_from: null,
    marker: null,
    structure: null,
    versions: 1,
    problems: 1,
    match_id: null,
    reference_similarity: null,
    review: 'unreviewed',
    review_note: '',
    review_changed: false,
    reasons: [
      { habit: 'tie_nullptr', shown: true },
      { habit: 'std_prefix', shown: true },
      { habit: 'commented_code', shown: false },
    ],
  },
  {
    problem_id: 1,
    label: 'A',
    title: 'Maximum Subarray',
    user_id: 9,
    username: 'heidi',
    display_name: null,
    disqualified: false,
    submission_id: 31,
    score: 1.3,
    note: 'Fixed: the prefix sums now start at index one, as requested',
    stripped_from: 29,
    marker: 'zephyrTally',
    structure: null,
    versions: 1,
    problems: 1,
    match_id: null,
    reference_similarity: null,
    review: 'unreviewed',
    review_note: '',
    review_changed: false,
    reasons: [{ habit: 'global_array', shown: true }],
  },
];

export const MATCHES = [
  match(
    1,
    [8, 'grace', 'Grace Wu'],
    'claude-opus-5-5 · direct #1',
    0.93,
    'unreviewed',
  ),
  match(
    2,
    [9, 'heidi', 'Heidi Xu'],
    'deepseek-chat · student #2',
    0.81,
    'dismissed',
  ),
  match(
    3,
    [10, 'ivan', 'Ivan Zhou'],
    'deepseek-chat · direct #1',
    0.77,
    'confirmed',
    'B',
  ),
];

const REFERENCES: ReferenceRow[] = (
  [
    ['claude-opus-5-5 · direct #1', 'cpp', 19],
    ['claude-opus-5-5 · student #2', 'cpp', 24],
    ['claude-opus-5-5 · explained #3', 'python3', 12],
    ['deepseek-chat · direct #1', 'cpp', 21],
    ['deepseek-chat · student #2', 'cpp', 27],
    ['deepseek-chat · explained #3', 'python3', 14],
  ] satisfies [string, string, number][]
).map(([label, language, lines], i) => ({
  id: 101 + i,
  problem_id: 1,
  label,
  language,
  lines,
  added_at: HOUR_AGO,
}));

export const OVERVIEW: Overview = {
  problems: [
    {
      problem_id: 1,
      label: 'A',
      title: 'Maximum subarray',
      run_id: 11,
      run_status: 'done',
      run_trigger: 'auto',
      run_error: null,
      run_created_at: HOUR_AGO,
      run_finished_at: HOUR_AGO,
      submissions: 148,
      pairs: 37,
      flag_at: 0.75,
      flag_own: false,
      flagged: 3,
      flagged_unreviewed: 2,
      outdated: 4,
      confirmed: 0,
      pending: false,
      has_results: true,
      reference_count: 6,
      reference_status: 'done',
      reference_pass_id: 11,
      reference_error: null,
      reference_flagged: 2,
      reference_flagged_unreviewed: 2,
    },
    {
      problem_id: 2,
      label: 'B',
      title: 'Shortest path',
      run_id: 12,
      run_status: 'done',
      run_trigger: 'auto',
      run_error: null,
      run_created_at: HOUR_AGO,
      run_finished_at: HOUR_AGO,
      submissions: 96,
      pairs: 12,
      flag_at: 0.75,
      flag_own: false,
      flagged: 1,
      flagged_unreviewed: 0,
      outdated: 0,
      confirmed: 1,
      pending: false,
      has_results: true,
      reference_count: 3,
      reference_status: 'done',
      reference_pass_id: 12,
      reference_error: null,
      reference_flagged: 1,
      reference_flagged_unreviewed: 0,
    },
    {
      problem_id: 3,
      label: 'C',
      title: 'Tree queries',
      run_id: null,
      run_status: null,
      run_trigger: null,
      run_error: null,
      run_created_at: null,
      run_finished_at: null,
      submissions: null,
      pairs: null,
      flag_at: null,
      flag_own: false,
      flagged: 0,
      flagged_unreviewed: 0,
      outdated: 0,
      confirmed: 0,
      pending: false,
      has_results: false,
      reference_count: 0,
      reference_status: null,
      reference_pass_id: null,
      reference_error: null,
      reference_flagged: 0,
      reference_flagged_unreviewed: 0,
    },
  ],
  flag_threshold: 75,
  flag_per_problem: false,
  reference_flag_threshold: 80,
  import_options: {
    zip_bytes: 1433600,
    source_bytes: 65536,
    max_files: 500,
    expanded_bytes: 2097152,
    languages: [
      { id: 'cpp', name: 'C++', extensions: ['cpp', 'cc', 'hpp', 'h'] },
      { id: 'python3', name: 'Python', extensions: ['py'] },
    ],
  },
  min_similarity: 30,
  auto_check: true,
  contest_ended: true,
  auto_queued: true,
};

const ATTEMPT: Attempt = {
  elapsed_ms: 32000,
  id: 10,
  problem_id: 1,
  label: 'A',
  title: 'Maximum subarray',
  username: 'alice',
  display_name: 'Alice Wang',
  user_id: 2,
  language: 'cpp',
  created_at: HOUR_AGO,
  bytes: 413,
  score: 0,
  status: 'Judged',
  verdict: 'WrongAnswer',
  attempt: 1,
  previous_id: null,
  match_id: null,
  match_similarity: null,
  ai_flags: [],
};
const list = <T>(rows: T[]): Page<T> => ({
  data: rows,
  pagination: { page: 1, per_page: 25, total: rows.length, total_pages: 1 },
});
const data = <T>(value: T): Data<T> => ({ data: value });
export const ROUTES: MockRoute[] = [
  [
    'GET',
    new RegExp(`^${BASE}/history$`),
    () =>
      list<Attempt>([
        ATTEMPT,
        {
          ...ATTEMPT,
          id: 11,
          attempt: 2,
          elapsed_ms: 103000,
          previous_id: 10,
          match_id: 42,
          match_similarity: 0.89,
          ai_flags: ['habits', 'structure'],
          verdict: 'Accepted',
          score: 100,
        },
      ]),
  ],
  [
    'GET',
    new RegExp(`^${BASE}/common/10$`),
    () => data(SOURCE_B.split('\n').slice(1, 6)),
  ],
  [
    'GET',
    new RegExp(`^${BASE}/common$`),
    () =>
      list<Passage>([
        {
          id: 10,
          problem_id: 1,
          label: 'A',
          title: 'Maximum subarray',
          language: 'cpp',
          submission_id: 11,
          first_line: 2,
          last_line: 6,
          holders: 15,
          length: 3,
        },
      ]),
  ],

  [
    'GET',
    new RegExp('^' + BASE + '/common/10/users$'),
    () =>
      list<SharedUser>([
        { user_id: 2, username: 'alice', display_name: 'Alice Wang' },
        { user_id: 3, username: 'bob', display_name: 'Bob Li' },
      ]),
  ],
  [
    'POST',
    new RegExp('^' + BASE + '/references/[0-9]+/edit$'),
    () => data<Updated>({ updated: 1 }),
  ],
  ['GET', new RegExp(`^${BASE}/overview$`), () => data(OVERVIEW)],
  ['GET', new RegExp(`^${BASE}/pairs$`), () => list(PAIRS)],
  [
    'GET',
    new RegExp(`^${BASE}/pairs/\\d+$`),
    (url) =>
      url.pathname.endsWith('/pairs/3')
        ? data<PairDetail>({
            pair: PAIRS[2],
            left_total: 40,
            right_total: 40,
            fragments: PACKED_FRAGMENTS,
            left: { language: 'cpp', source: SOURCE_PACKED },
            right: { language: 'cpp', source: SOURCE_ONE_LINE },
          })
        : url.pathname.endsWith('/pairs/2')
          ? data<PairDetail>({
              pair: PAIRS[1],
              left_total: 70,
              right_total: 70,
              // Every line is matched, so nothing folds, and the longest
              // match starts well below the top of each pane.
              fragments: [
                { left: [1, 49], right: [1, 49], length: 8 },
                { left: [50, 70], right: [50, 70], length: 25 },
              ],
              left: { language: 'cpp', source: SOURCE_LONG },
              right: { language: 'cpp', source: SOURCE_LONG },
            })
          : data<PairDetail>({
              pair: PAIRS[0],
              left_total: 52,
              right_total: 53,
              fragments: [
                { left: [3, 6], right: [4, 9], length: 18 },
                { left: [7, 13], right: [10, 17], length: 21 },
              ],
              left: { language: 'cpp', source: SOURCE_A },
              right: { language: 'cpp', source: SOURCE_B },
            }),
  ],
  [
    'GET',
    new RegExp(`^${BASE}/clusters$`),
    () =>
      data<Cluster[]>([
        {
          problem_id: 1,
          label: 'A',
          title: 'Maximum subarray',
          members: [
            {
              user_id: 2,
              username: 'alice',
              display_name: 'Alice Wang',
              submission_id: 10,
            },
            {
              user_id: 3,
              username: 'bob',
              display_name: 'Bob Li',
              submission_id: 11,
            },
            {
              user_id: 4,
              username: 'carol',
              display_name: 'Carol Chen',
              submission_id: 21,
            },
          ],
          pair_ids: [1, 2],
          max_similarity: 0.97,
          mean_similarity: 0.94,
        },
        // A large group and many small ones, so both collapse.
        group(2, 'B', 'Shortest path', 100, 20),
        ...Array.from({ length: 14 }, (_, i) =>
          group(2, 'B', 'Shortest path', 200 + i * 2, 2),
        ),
      ]),
  ],
  [
    'GET',
    new RegExp(`^${BASE}/habits$`),
    (): HabitPage => ({
      data: HABITS,
      profile: {
        fitted: true,
        model_programs: 178,
        needed_programs: 30,
        field_programs: 9126,
      },
      flag_one_in: 200,
      to_review: HABITS.length,
      structure_problems: 1,
      structure_needs: { references: 5, submissions: 30 },
      pagination: {
        page: 1,
        per_page: 25,
        total: HABITS.length,
        total_pages: 1,
      },
    }),
  ],
  ['GET', new RegExp(`^${BASE}/reference-matches$`), () => list(MATCHES)],
  [
    'GET',
    new RegExp(`^${BASE}/reference-matches/\\d+$`),
    (url) =>
      data<MatchDetail>({
        match: url.pathname.endsWith('/42')
          ? { ...MATCHES[0], id: 42, submission_id: 11, best: false }
          : MATCHES[0],
        left_total: 31,
        right_total: 33,
        fragments: [{ left: [6, 13], right: [7, 13], length: 14 }],
        left: { language: 'cpp', source: SOURCE_A },
        right: { language: 'cpp', source: SOURCE_AI },
      }),
  ],
  [
    'POST',
    new RegExp(`^${BASE}/habits/reviews$`),
    () => data<Updated>({ updated: 1 }),
  ],
  [
    'GET',
    new RegExp(`^${BASE}/habits/structure/\\d+$`),
    () =>
      data<Likeness>({
        problem_id: 2,
        label: 'B',
        title: 'A Problem With A Rather Long Title That Does Not Fit',
        user_id: 8,
        username: 'grace',
        display_name: 'Grace Wu',
        submission_id: 21,
        score: 7.4,
        alike: 0.62,
        reference_id: 3,
        reference_label: 'claude-opus-5-5 #2',
        fragments: [{ left: [6, 13], right: [7, 13], length: 14 }],
        left: { language: 'cpp', source: SOURCE_A },
        right: { language: 'cpp', source: SOURCE_AI },
      }),
  ],
  [
    'GET',
    new RegExp(`^${BASE}/references$`),
    (url) =>
      data<ReferenceRow[]>(
        REFERENCES.filter(
          (r) => String(r.problem_id) === url.searchParams.get('problem_id'),
        ),
      ),
  ],
  [
    'GET',
    new RegExp(`^${BASE}/references/\\d+$`),
    () => data<ReferenceSource>({ ...REFERENCES[0], source: SOURCE_AI }),
  ],
  [
    'GET',
    new RegExp(`^${BASE}/reference-brief$`),
    () =>
      data<ReferenceBrief>({
        contest_id: 1,
        problems: OVERVIEW.problems.map((p) => ({
          problem_id: p.problem_id,
          label: p.label,
          title: p.title,
          statement: 'Statement',
          time_limit: 1000,
          memory_limit: 262144,
        })),
        languages: ['cpp', 'python3'],
      }),
  ],
  [
    'POST',
    new RegExp(`^${BASE}/references$`),
    () => data<Added>({ added: 2, skipped: 1 }),
  ],
  [
    'POST',
    new RegExp(`^${BASE}/reference-reviews$`),
    () => data<Updated>({ updated: 1 }),
  ],
  ['POST', new RegExp(`^${BASE}/runs$`), () => data<Queued>({ queued: 3 })],
  [
    'POST',
    new RegExp(`^${BASE}/reviews$`),
    () => data<Updated>({ updated: 2 }),
  ],
];
