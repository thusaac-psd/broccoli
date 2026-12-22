import { cursorPage, submission } from '../../../../packages/web/e2e/api';
import { liveViewChecks } from '../../../../packages/web/e2e/live';
import { makeBracket, makeMatch } from '../src/lib/fixtures.test-util.ts';

// A match sheet's submission feed reads a player's submissions again when
// the contest's submissions change, and polls while the stream is down.

const BRACKET =
  /^\/p\/codelink-bracket\/api\/plugins\/codelink-bracket\/contests\/1\/bracket$/;
const MATCH =
  /^\/p\/codelink-bracket\/api\/plugins\/codelink-bracket\/contests\/1\/matches\/1$/;

/** Alice (user 2) against Bob, decided, so the sheet itself stops polling. */
const MATCH_1 = makeMatch({
  id: 1,
  stage_count: 1,
  player_a: 2,
  player_b: 3,
  score_a: 2,
  state: 'decided',
  winner: 2,
});

liveViewChecks([
  {
    name: "a match sheet's submission feed",
    viewer: 'admin',
    path: '/contests/1/rankings',
    served: {
      plugins: ['codelink-bracket'],
      contestType: 'codelink-bracket',
      pluginRoutes: [
        ['GET', BRACKET, () => makeBracket([MATCH_1])],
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
