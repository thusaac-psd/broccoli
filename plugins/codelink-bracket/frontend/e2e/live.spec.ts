import { cursorPage, submission } from '../../../../packages/web/e2e/api';
import { liveViewChecks } from '../../../../packages/web/e2e/live';

// A match sheet's submission feed reads a player's submissions again when
// the contest's submissions change, and polls while the stream is down.

const BRACKET =
  /^\/p\/codelink-bracket\/api\/plugins\/codelink-bracket\/contests\/1\/bracket$/;
const MATCH =
  /^\/p\/codelink-bracket\/api\/plugins\/codelink-bracket\/contests\/1\/matches\/1$/;

/** Alice (user 2) against Bob, decided, so the sheet itself stops polling. */
const MATCH_1 = {
  id: 1,
  round: 1,
  stage_count: 1,
  kind: 'elimination',
  third_place_enabled: false,
  stage_start_at_ms: null,
  ordering_deadline_ms: null,
  next_game_at_ms: null,
  pos: 0,
  player_a: 2,
  player_b: 3,
  player_a_name: 'alice',
  player_b_name: 'bob',
  group_a: [1, 2, 3],
  group_b: [4, 5, 6],
  order_a: null,
  order_b: null,
  tiebreak_problem: null,
  viewer_problem_ids: [],
  wins_to_advance: 2,
  score_a: 2,
  score_b: 0,
  state: 'decided',
  winner: 2,
  decided_at_ms: 0,
  awaiting_submission_id: null,
  adjudication_reason: null,
  current_xiaoju_index: null,
  current_xiaoju_deadline_ms: null,
  current_xiaoju_opened_at_ms: null,
  games: [],
  starts_at_ms: null,
};

liveViewChecks([
  {
    name: "a match sheet's submission feed",
    viewer: 'admin',
    path: '/contests/1/rankings',
    served: {
      plugins: ['codelink-bracket'],
      contestType: 'codelink-bracket',
      pluginRoutes: [
        ['GET', BRACKET, () => ({ player_count: 2, matches: [MATCH_1] })],
        ['GET', MATCH, () => MATCH_1],
      ],
    },
    show: async (page) => {
      await page.getByText('alice').first().click();
      await page.getByRole('dialog').waitFor();
    },
    reads: /^\/contests\/1\/submissions$/,
    readsQuery: /[?&]user_id=2(&|$)/,
    change: { topic: 'submissions', contest: 1 },
    pollsWithinMs: 15_000,
    pending: async (page) => {
      await page.route(/\/api\/v1\/contests\/1\/submissions(\?|$)/, (route) =>
        route.fulfill({
          json: cursorPage([
            {
              ...submission(8, 2, 'Accepted'),
              status: 'Running',
              verdict: null,
            },
          ]),
        }),
      );
    },
  },
]);
