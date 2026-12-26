// The studio's API as the browser checks see it: `mockApi` answers with
// these whenever it serves the plugin. A check's own show or board goes in
// its `pluginRoutes`, which answer first.
import type { MockRoute } from '../../../../packages/web/e2e/api';
import {
  board,
  ceremony,
  danmaku,
  FEED,
  FEED_TOKEN,
  feeds,
  recording,
  runs,
  show,
} from './data';
import { studio } from './studio';

const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);

export const ROUTES: MockRoute[] = [
  studio('GET /show', () => show('board')),
  studio('GET /feeds', () => feeds()),
  studio('GET /activity', () => ({ working: [] })),
  studio('GET /slates', () => ({ slates: [], max: 100 })),
  studio('GET /log', () => ({ entries: [] })),
  studio('GET /kit', () => ({
    version: 0,
    kit: { sponsors: [], tone: 'dark' },
  })),
  studio('GET /venue', () => ({
    version: 0,
    plan: { groups: [{ id: 'hall', name: '', item: { kind: 'program' } }] },
    screens: [],
  })),
  studio('GET /floor', () => ({ places: [] })),
  studio('GET /capture', () => ({
    code: null,
    code_expires_in_secs: null,
    paused: false,
    thumbs: true,
    activity: false,
    on_demand: false,
    started: false,
    guessing: false,
    after_end: false,
    over: false,
    agents: [],
    teams: [],
  })),
  studio('GET /recording', () => recording()),
  studio('GET /danmaku', () => danmaku()),
  studio('GET /recording/notice', () => ({
    capture: false,
    mode: 'off',
    retention_days: 30,
    activity: false,
  })),
  studio('GET /relay/feeds', () => ({
    heard_secs_ago: null,
    addresses: [],
    up: 0,
    expected: 0,
    teams: [],
  })),
  studio('GET /feeds/token', () => ({
    token: FEED_TOKEN,
    screens: true,
    expires_in_secs: 600,
  })),
  ['GET', at(`${FEED}/board`), () => board(false)],
  ['GET', at(`${FEED}/runs`), () => runs(false)],
  ['GET', at(`${FEED}/ceremony`), () => ceremony({ started: false })],
  ['POST', /^\/contests\/1\/broadcast\/heartbeat$/, () => ({})],
  ['POST', /^\/contests\/1\/broadcast\/issues$/, () => ({})],
  ['GET', /^\/contests\/1\/broadcast\/health$/, () => ({ sources: [] })],
];
