// The balloons plugin's API as the browser checks see it: `mockApi` answers
// with these whenever it serves the plugin.
import { type MockRoute } from '../../../../packages/web/e2e/api';

const BASE = '/p/balloons/api/plugins/balloons/contests/1';

export const ROUTES: MockRoute[] = [
  // The Staff section counts the balloons waiting.
  [
    'GET',
    new RegExp(`^${BASE}/summary$`),
    () => ({ enabled: true, waiting: 3, mine: 0 }),
  ],
];
