// The Codelink bracket plugin's API as the browser checks see it: `mockApi`
// answers with these whenever it serves the plugin.
import type { MockRoute } from '../../../../packages/web/e2e/api';
import { makeBracket } from '../src/lib/fixtures.test-util.ts';

export const ROUTES: MockRoute[] = [
  [
    'GET',
    /^\/p\/codelink-bracket\/api\/plugins\/codelink-bracket\/contests\/1\/bracket$/,
    () => makeBracket(),
  ],
];
