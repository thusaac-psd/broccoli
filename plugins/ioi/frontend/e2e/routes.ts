// The IOI plugin's API as the browser checks see it: `mockApi` answers with
// these whenever it serves the plugin.
import type { MockRoute } from '../../../../packages/web/e2e/api';
import { listedPage } from '../../../../packages/web/e2e/listed';
import type { ContestInfo, ScoreboardView } from '../src/contract.gen';

export const SCOREBOARD: MockRoute = [
  'GET',
  /^\/p\/ioi\/api\/plugins\/ioi\/contests\/1\/scoreboard$/,
  (url) =>
    listedPage(
      {
        phase: 'during',
        live: true,
        scoring_mode: 'sum_best_subtask',
        feedback_level: 'full',
        scoreboard_visibility: 'all_contest_viewers',
        scoreboard_tiebreaker: 'equal_rank',
        max_scores: { '1': 100 },
        problems: [{ problem_id: 1, label: 'C' }],
        full_board: true,
        rankings: [
          {
            rank: 1,
            user_id: 2,
            username: 'alice',
            display_name: 'Alice',
            total_score: 40,
            total_time_seconds: 600,
            problems: [{ problem_id: 1, score: 40, max_score: 100 }],
          },
        ],
      } satisfies ScoreboardView,
      url,
      'rankings',
    ),
];

export const ROUTES: MockRoute[] = [
  [
    'GET',
    /^\/p\/ioi\/api\/plugins\/ioi\/contests\/1\/info$/,
    () =>
      ({
        scoring_mode: 'sum_best_subtask',
        feedback_level: 'full',
        scoreboard_visibility: 'all_contest_viewers',
        scoreboard_tiebreaker: 'equal_rank',
        token_mode: 'none',
      }) satisfies ContestInfo,
  ],
  SCOREBOARD,
];
