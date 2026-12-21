// The studio's API as the browser checks see it: `mockApi` answers with
// these whenever it serves the plugin. A check's own show or board goes in
// its `pluginRoutes`, which answer first.
import type { MockRoute } from '../../../../packages/web/e2e/api';
import {
  ACTIVITY,
  board,
  CAPTURE,
  ceremony,
  DANMAKU,
  danmaku,
  FEED,
  FEED_TOKEN,
  FEEDS,
  FLOOR,
  KIT,
  LOG,
  NOTICE,
  RECORDING,
  recording,
  RELAY,
  runs,
  SHOW,
  show,
  SLATES,
} from './data';

const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);

export const ROUTES: MockRoute[] = [
  ['GET', at(SHOW), () => show('board')],
  [
    'GET',
    at(FEEDS),
    () => ({
      relay_url: null,
      tokens_enforced: false,
      screens_while_held: false,
      results: 'open',
      hold: 'never',
      started: true,
      ended: false,
    }),
  ],
  ['GET', at(ACTIVITY), () => ({ working: [] })],
  ['GET', at(SLATES), () => ({ slates: [], max: 100 })],
  ['GET', at(LOG), () => ({ entries: [] })],
  ['GET', at(KIT), () => ({ version: 0, kit: { sponsors: [], tone: 'dark' } })],
  ['GET', at(FLOOR), () => ({ places: [] })],
  [
    'GET',
    at(CAPTURE),
    () => ({
      code: null,
      code_expires_in_secs: null,
      paused: false,
      thumbs: true,
      activity: false,
      on_demand: false,
      started: false,
      guessing: false,
      agents: [],
      teams: [],
    }),
  ],
  ['GET', at(RECORDING), () => recording()],
  ['GET', at(DANMAKU), () => danmaku()],
  [
    'GET',
    at(NOTICE),
    () => ({
      capture: false,
      mode: 'off',
      retention_days: 30,
      activity: false,
    }),
  ],
  [
    'GET',
    at(RELAY),
    () => ({
      heard_secs_ago: null,
      addresses: [],
      up: 0,
      expected: 0,
      teams: [],
    }),
  ],
  [
    'GET',
    at(`${FEEDS}/token`),
    () => ({ token: FEED_TOKEN, expires_in_secs: 600 }),
  ],
  ['GET', at(`${FEED}/board`), () => board(false)],
  ['GET', at(`${FEED}/runs`), () => runs(false)],
  ['GET', at(`${FEED}/ceremony`), () => ceremony({ started: false })],
  ['POST', /^\/contests\/1\/broadcast\/heartbeat$/, () => ({})],
  ['POST', /^\/contests\/1\/broadcast\/issues$/, () => ({})],
  ['GET', /^\/contests\/1\/broadcast\/health$/, () => ({ sources: [] })],
];
