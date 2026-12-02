// The ICPC plugin's API as the browser checks see it: `mockApi` answers with
// these whenever it serves the plugin.
import type { MockRoute } from '../../../../packages/web/e2e/api';
import { listedPage } from '../../../../packages/web/e2e/listed';

export const STANDINGS: MockRoute = [
  'GET',
  /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/standings$/,
  (url) =>
    listedPage(
      {
        phase: 'during',
        live: true,
        penalty_minutes: 20,
        problem_labels: ['A', 'B', 'C'],
        full_board: true,
        rows: [
          {
            rank: 1,
            user_id: 2,
            username: 'alice',
            display_name: 'Alice',
            solved: 1,
            penalty: 23,
            // A cell of every kind: first solve, attempts, frozen attempts.
            problems: {
              A: {
                attempts: 2,
                solved: true,
                time: 3,
                penalty: 23,
                first_solve: true,
              },
              B: { attempts: 3, solved: false },
              C: { attempts: 1, solved: false, pending: 2 },
            },
          },
        ],
      },
      url,
    ),
];

export const ROUTES: MockRoute[] = [
  [
    'GET',
    /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/info$/,
    () => ({
      penalty_minutes: 20,
      count_compile_error: false,
      show_test_details: false,
    }),
  ],
  STANDINGS,
];
