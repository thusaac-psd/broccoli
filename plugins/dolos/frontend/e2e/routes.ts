// The dolos plugin's API as the browser checks see it: `mockApi` answers
// with these whenever it serves the plugin.
import { type MockRoute, NOW } from '../../../../packages/web/e2e/api';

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

const SOURCE_LONG = Array.from(
  { length: 70 },
  (_, i) => `int step${i + 1} = ${i + 1};`,
).join('\n');

const pair = (
  id: number,
  left: [number, string, string],
  right: [number, string, string],
  similarity: number,
  review: string,
  label = 'A',
) => ({
  id,
  problem_id: label === 'A' ? 1 : 2,
  label,
  title: label === 'A' ? 'Maximum subarray' : 'Shortest path',
  grammar: 'cpp',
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

const PAIRS = [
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
) => ({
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

export const OVERVIEW = {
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
      flagged: 3,
      flagged_unreviewed: 2,
      confirmed: 0,
      pending: false,
      has_results: true,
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
      flagged: 1,
      flagged_unreviewed: 0,
      confirmed: 1,
      pending: false,
      has_results: true,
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
      flagged: 0,
      flagged_unreviewed: 0,
      confirmed: 0,
      pending: false,
      has_results: false,
    },
  ],
  flag_threshold: 75,
  min_similarity: 30,
  auto_check: true,
  contest_ended: true,
  auto_queued: true,
};

export const ROUTES: MockRoute[] = [
  ['GET', new RegExp(`^${BASE}/overview$`), () => ({ data: OVERVIEW })],
  [
    'GET',
    new RegExp(`^${BASE}/pairs$`),
    () => ({
      data: PAIRS,
      pagination: {
        page: 1,
        per_page: 25,
        total: PAIRS.length,
        total_pages: 1,
      },
    }),
  ],
  [
    'GET',
    new RegExp(`^${BASE}/pairs/\\d+$`),
    (url) =>
      url.pathname.endsWith('/pairs/2')
        ? {
            data: {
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
            },
          }
        : {
            data: {
              pair: PAIRS[0],
              left_total: 52,
              right_total: 53,
              fragments: [
                { left: [3, 6], right: [4, 9], length: 18 },
                { left: [7, 13], right: [10, 17], length: 21 },
              ],
              left: { language: 'cpp', source: SOURCE_A },
              right: { language: 'cpp', source: SOURCE_B },
            },
          },
  ],
  [
    'GET',
    new RegExp(`^${BASE}/clusters$`),
    () => ({
      data: [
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
      ],
    }),
  ],
  ['POST', new RegExp(`^${BASE}/runs$`), () => ({ data: { queued: 3 } })],
  ['POST', new RegExp(`^${BASE}/reviews$`), () => ({ data: { updated: 2 } })],
];
