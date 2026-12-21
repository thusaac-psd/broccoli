import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardRow, RelayFeed, RelayTeam } from './types.ts';
import {
  liveTiles,
  nextCap,
  playOrder,
  schools,
  seatLabel,
  tileWhy,
  WALL_AROUND,
  WALL_LIVE_MAX,
  WALL_LIVE_MIN,
  WALL_TOP,
  type WallOptions,
  wallTeams,
  warmth,
} from './wall.ts';

const rows: BoardRow[] = Array.from({ length: 40 }, (_, i) => ({
  rank: i + 1,
  user_id: 100 + i,
  username: `t${i}`,
  display_name: `Team ${i}`,
  organization: i % 2 ? 'Peking University' : 'Tsinghua University',
  cells:
    i === 7
      ? [{ status: 'pending', pending: 1 }]
      : i === 9
        ? [{ status: 'solved', pending: 1 }]
        : [{ status: 'untried' }],
}));

const options = (over: Partial<WallOptions> = {}): WallOptions => ({
  filter: 'all',
  around: null,
  suggested: [],
  school: null,
  query: '',
  seats: new Map([[107, { room: 'A', seat: '12' }]]),
  ...over,
});

const ids = (shown: BoardRow[]) => shown.map((row) => row.user_id);

test('the wall shows every team in board order, or the top of it', () => {
  assert.deepEqual(ids(wallTeams(rows, options())), ids(rows));
  assert.equal(wallTeams(rows, options({ filter: 'top' })).length, WALL_TOP);
});

test('around shows the chosen team with its neighbours, and nothing without one', () => {
  const shown = ids(
    wallTeams(rows, options({ filter: 'around', around: 120 })),
  );
  assert.equal(shown.length, WALL_AROUND * 2 + 1);
  assert.equal(shown[WALL_AROUND], 120);
  assert.deepEqual(
    ids(wallTeams(rows, options({ filter: 'around', around: 100 }))).slice(
      0,
      2,
    ),
    [100, 101],
  );
  assert.deepEqual(wallTeams(rows, options({ filter: 'around' })), []);
});

test('pending shows teams with a run waiting on a problem they have not solved', () => {
  assert.deepEqual(ids(wallTeams(rows, options({ filter: 'pending' }))), [107]);
});

test('suggested keeps the order of the suggestions, each team once', () => {
  assert.deepEqual(
    ids(
      wallTeams(
        rows,
        options({ filter: 'suggested', suggested: [130, 102, 130, 999] }),
      ),
    ),
    [130, 102],
  );
});

test('a school and a typed name or seat narrow any filter', () => {
  const peking = wallTeams(
    rows,
    options({ filter: 'top', school: 'Peking University' }),
  );
  assert.deepEqual(ids(peking), [101, 103, 105, 107, 109, 111]);
  assert.deepEqual(
    ids(wallTeams(rows, options({ query: 'team 3' }))),
    [103, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139],
  );
  assert.deepEqual(ids(wallTeams(rows, options({ query: 'a 12' }))), [107]);
  assert.deepEqual(
    ids(wallTeams(rows, options({ query: ' 12 ' }))),
    [107, 112],
  );
  assert.deepEqual(schools(rows), ['Peking University', 'Tsinghua University']);
  assert.equal(seatLabel({ room: null, seat: '7' }), '7');
  assert.equal(seatLabel(undefined), null);
});

test('only tiles on screen play, in wall order, up to the cap, and none while hidden', () => {
  const order = [1, 2, 3, 4, 5];
  assert.deepEqual([...liveTiles(order, new Set([5, 2, 4]), 2, false)], [2, 4]);
  assert.deepEqual([...liveTiles(order, new Set(order), 9, true)], []);
});

test('the cap halves while the console stutters and grows back once smooth', () => {
  assert.equal(nextCap(WALL_LIVE_MAX, 400), WALL_LIVE_MAX / 2);
  assert.equal(nextCap(WALL_LIVE_MIN, 400), WALL_LIVE_MIN);
  assert.equal(nextCap(24, 150), 24);
  assert.equal(nextCap(24, 40), 28);
  assert.equal(nextCap(WALL_LIVE_MAX, 40), WALL_LIVE_MAX);
});

const feed = (state: RelayFeed['state']): RelayFeed => ({
  state,
  readers: 0,
  kbps: null,
});
const team = (
  screen: RelayFeed['state'],
  cam: RelayFeed['state'],
): RelayTeam => ({
  user_id: 1,
  username: 't',
  display_name: 'T',
  room: null,
  seat: null,
  screen: feed(screen),
  cam: feed(cam),
  screen_thumb: feed(screen),
  cam_thumb: feed(cam),
});

test('a tile without a picture says why', () => {
  const base = { relay: true, thumbs: true, view: 'both' as const, live: true };
  assert.equal(tileWhy({ ...base, relay: false, team: undefined }), 'noRelay');
  assert.equal(
    tileWhy({ ...base, thumbs: false, team: undefined }),
    'copiesOff',
  );
  assert.equal(tileWhy({ ...base, team: team('never', 'never') }), 'never');
  assert.equal(tileWhy({ ...base, team: team('down', 'never') }), 'down');
  // One feed up is enough for a tile showing both.
  assert.equal(tileWhy({ ...base, team: team('down', 'up') }), null);
  assert.equal(
    tileWhy({ ...base, view: 'screen', team: team('down', 'up') }),
    'down',
  );
  assert.equal(
    tileWhy({ ...base, live: false, team: team('up', 'up') }),
    'resting',
  );
});

test('a tile whose small copy dropped while its full feed runs says so', () => {
  const base = { relay: true, thumbs: true, view: 'both' as const, live: true };
  const lost = { ...team('up', 'up'), screen_thumb: feed('down') };
  assert.equal(tileWhy({ ...base, team: lost }), 'copyLost');
  assert.equal(tileWhy({ ...base, view: 'screen', team: lost }), 'copyLost');
  // The webcam view plays the webcam copy, which still runs.
  assert.equal(tileWhy({ ...base, view: 'cam', team: lost }), null);
  // A copy not yet sent is the machine starting, not a loss.
  const starting = { ...team('up', 'up'), screen_thumb: feed('never') };
  assert.equal(tileWhy({ ...base, team: starting }), null);
});

test('the play slots go only to tiles whose team sends a picture', () => {
  const [never, down, lost, up, unheard] = rows;
  const teams = new Map<number, RelayTeam>([
    [never!.user_id, team('never', 'never')],
    [down!.user_id, team('down', 'down')],
    [lost!.user_id, { ...team('up', 'up'), screen_thumb: feed('down') }],
    [up!.user_id, team('up', 'up')],
  ]);
  const five = rows.slice(0, 5);
  const order = playOrder(five, { thumbs: true, teams, view: 'both' });
  // A team the relay has not named yet still gets to try.
  assert.deepEqual(order, [up!.user_id, unheard!.user_id]);
  const visible = new Set(five.map((row) => row.user_id));
  assert.deepEqual([...liveTiles(order, visible, 1, false)], [up!.user_id]);
  // Webcams alone: a lost screen copy no longer keeps a tile off.
  assert.deepEqual(playOrder(five, { thumbs: true, teams, view: 'cam' }), [
    lost!.user_id,
    up!.user_id,
    unheard!.user_id,
  ]);
  assert.deepEqual(playOrder(five, { thumbs: false, teams, view: 'both' }), []);
});

test('with on-demand feeds a cold team still plays its small copies, and says whether a cut plays the full feed at once', () => {
  const base = { relay: true, thumbs: true, view: 'both' as const, live: true };
  const cold = {
    ...team('cold', 'cold'),
    screen_thumb: feed('up'),
    cam_thumb: feed('up'),
  };
  assert.equal(tileWhy({ ...base, team: cold }), null);
  assert.equal(tileWhy({ ...base, view: 'cam', team: cold }), null);
  const half = { ...team('up', 'cold'), cam_thumb: feed('up') };
  assert.equal(warmth(half, 'both', true), 'warm');
  assert.equal(warmth(half, 'screen', true), 'warm');
  assert.equal(warmth(half, 'cam', true), 'cold');
  // Nothing to say with on-demand off, without the relay's word, or for a
  // feed that is down rather than held back.
  assert.equal(warmth(half, 'both', false), null);
  assert.equal(warmth(undefined, 'both', true), null);
  assert.equal(warmth(team('down', 'down'), 'both', true), null);
});
