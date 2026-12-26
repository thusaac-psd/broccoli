// A finals board as the overlays' browser checks see it: 200 teams and 13
// problems in the contest-neutral feed shapes, with the long names a real
// board has, so every scene is checked against them.
import { crc32, deflateSync } from 'node:zlib';

import { CONTEST_TYPE, NOW, type Page } from '../../../../packages/web/e2e/api';
import type { BroadcastScope } from '../src/console/api';
import type {
  AgentReport,
  AgentView,
  CaptureView,
  Danmaku,
  FeedSettings,
  FeedStatus,
  Floor,
  RecordingView,
  RelayStatus,
  Show,
} from '../src/contract.gen';
import { showOf } from '../src/feed/show-fixture';

export const FEED = `/p/${CONTEST_TYPE}/api/plugins/${CONTEST_TYPE}/contests/1`;
export const SHOW = '/p/studio/api/plugins/studio/contests/1/show';
/** The contest's slates, as the console lists them. */
export const SLATES = SHOW.replace(/\/show$/, '/slates');
/** The show's log of moves, as the console lists it. */
export const LOG = SHOW.replace(/\/show$/, '/log');
/** The contest's brand kit: empty unless a check sets one. */
export const KIT = SHOW.replace(/\/show$/, '/kit');
export const FLOOR = SHOW.replace(/\/show$/, '/floor');
/** Where team feeds play from: no relay unless a check sets one. */
export const FEEDS = SHOW.replace(/\/show$/, '/feeds');
export const ACTIVITY = SHOW.replace(/\/show$/, '/activity');
/** The feed token the mocked studio hands a screen for the relay. */
export const FEED_TOKEN = 'ft_e2e_token';

const LABELS = 'ABCDEFGHIJKLM'.split('');
const NAMES = [
  '炸鸡块不加辣',
  'Accepted on First Try',
  '我们都是红太阳',
  '今天也要AC',
  '三个臭皮匠顶个诸葛亮队',
  'Segment Tree Beats',
  '睡醒再说',
  '不开O2不改名',
  '暴力出奇迹',
  'QwQ',
  '小绿瓶',
  '你说得对但是',
];

/** Names past any sensible length, for the stress check. */
const EXTREME_NAMES = [
  '北京理工大学计算机学院第一届程序设计竞赛冠军候选超长队名测试用队伍',
  'The Quick Brown Fox Jumps Over The Lazy Dog Again And Again Team',
  'Supercalifragilisticexpialidociousandantidisestablishmentarianism',
  '我们的队名非常非常非常非常非常非常非常非常长',
];
const EXTREME_SCHOOL =
  'The University of Science and Technology of the Very Long Name Province';

const SCHOOLS = [
  '清华大学',
  '北京大学',
  '上海交通大学',
  'Zhejiang University',
  '中国科学技术大学',
  'Harbin Institute of Technology',
];
const MEMBERS = ['李华', 'Wang Fang', '张伟', 'Chen Jie', '刘洋', 'Zhao Lei'];

/** The content hash a mocked board names for team `i`'s school logo. */
export const logoHash = (i: number) => `logo${i % SCHOOLS.length}`;
/** The content hash of team `i`'s photo: the first twelve teams have one. */
export const photoHash = (i: number) => (i < 12 ? `photo${i}` : undefined);

/** A number from `seed`, the same on every run. */
const pick = (seed: number, n: number) => ((seed * 2654435761) >>> 0) % n;

export interface Cell {
  status: 'untried' | 'solved' | 'partial' | 'rejected' | 'pending';
  first_solve?: boolean;
  rejected?: number;
  pending?: number;
  solved_minute?: number;
  score?: number;
}

/** The board at the freeze, or live when `heldBack` is false. */
export function board(
  heldBack: boolean,
  {
    extreme = false,
    scored = false,
    teams = 200,
  }: { extreme?: boolean; scored?: boolean; teams?: number } = {},
) {
  const labels = extreme ? 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('') : LABELS;
  const rows = Array.from({ length: teams }, (_, i) => {
    // Fewer solves down the board, never more, so the fixture reads in
    // rank order: 11 for the first ten teams, then 10 for twenty, and so on.
    const solvedCount = Math.max(
      0,
      11 - Math.floor(i / 20) - (i % 20 >= 10 ? 1 : 0),
    );
    const cells: Cell[] = labels.map((_, j) => {
      const seed = i * 31 + j * 7 + 1;
      // The easier problems first: a team solves its first `solvedCount`
      // in a shuffled order.
      if ((j + pick(i, 3)) % 13 < solvedCount) {
        const rejected = pick(seed, 5) === 0 ? pick(seed, 3) + 1 : 0;
        return {
          status: 'solved',
          ...(scored ? { score: 100 } : {}),
          rejected,
          solved_minute: 10 + pick(seed, 220),
          first_solve: i < 13 && j === (i * 5) % 13,
        };
      }
      if (heldBack && pick(seed, 9) === 0) {
        return {
          status: 'pending',
          rejected: pick(seed, 2),
          pending: 1 + pick(seed, 2),
        };
      }
      if (pick(seed, 6) === 0) {
        return scored
          ? { status: 'partial', score: 10 * (1 + pick(seed, 8)) }
          : { status: 'rejected', rejected: 1 + pick(seed, 4) };
      }
      return { status: 'untried' };
    });
    const solved = cells.filter((cell) => cell.status === 'solved').length;
    return {
      rank: i + 1,
      user_id: 1000 + i,
      username: `team${String(i + 1).padStart(3, '0')}`,
      display_name:
        extreme && i % 3 === 0
          ? EXTREME_NAMES[(i / 3) % EXTREME_NAMES.length]!
          : i < NAMES.length
            ? NAMES[i]
            : `第 ${i + 1} 队 · Team ${i + 1}`,
      organization:
        extreme && i % 2 === 0 ? EXTREME_SCHOOL : SCHOOLS[i % SCHOOLS.length],
      members: [0, 1, 2].map((k) => MEMBERS[(i + k * 2) % MEMBERS.length]!),
      logo_hash: logoHash(i),
      photo_hash: photoHash(i),
      // A scored board carries a score and neither solved nor penalty.
      score: scored
        ? cells.reduce((sum, cell) => sum + (cell.score ?? 0), 0)
        : undefined,
      solved: scored ? undefined : solved,
      penalty_minutes: scored
        ? undefined
        : solved
          ? 600 + i * 37 + pick(i, 30)
          : 0,
      cells,
    };
  });
  return {
    held_back: heldBack,
    holds_from_seconds: 240 * 60,
    full: true,
    problems: labels.map((label, j) => ({ id: 100 + j, label })),
    rows,
  };
}

/**
 * Where `teams` teams sit, as the `floor` route answers: rooms of 96 seats,
 * the last one short, each seat labelled by its room's letter and a number,
 * and every machine named after its seat. Seat order is not team order.
 */
export function floor(teams: number): Floor {
  return {
    places: Array.from({ length: teams }, (_, i) => {
      // Teams sit in a shuffled order, so the map is not the board.
      const at = (i * 97) % teams;
      const room = Math.floor(at / 96);
      const letter = 'ABCDEFGH'[room]!;
      const seat = `${letter}${String((at % 96) + 1).padStart(2, '0')}`;
      return {
        user_id: 1000 + i,
        room: `Hall ${letter}`,
        seat,
        hostname: `lab-${seat.toLowerCase()}`,
      };
    }),
  };
}

/** The latest runs, newest first. */
export function runs(heldBack: boolean) {
  const verdicts = [
    'Accepted',
    'WrongAnswer',
    'TimeLimitExceeded',
    'Accepted',
    'RuntimeError',
  ];
  return {
    held_back: heldBack,
    runs: Array.from({ length: 12 }, (_, i) => {
      const team = pick(i + 3, 40);
      const verdict = verdicts[i % verdicts.length];
      const base = {
        id: 5000 - i,
        user_id: 1000 + team,
        username: `team${team}`,
        display_name:
          team < NAMES.length
            ? NAMES[team]
            : `第 ${team + 1} 队 · Team ${team + 1}`,
        problem_id: 100 + (i % 13),
        label: LABELS[(i * 5) % 13],
        contest_seconds: 3600 - i * 40,
        submitted_at_ms: NOW - i * 5000,
      };
      if (heldBack || i === 0) return { ...base, status: 'pending' };
      return {
        ...base,
        status: 'judged',
        judged_at_ms: base.submitted_at_ms + 2000,
        accepted: verdict === 'Accepted',
        verdict,
        first_solve: i === 1,
      };
    }),
  };
}

/** A show of version `version` with `scene` on air. */
export const show = (
  scene: string,
  params: Record<string, unknown> = {},
  version = 1,
): Show =>
  showOf({
    version,
    program: { scene, params },
    preview: { scene: 'blank', params: {} },
    changed_at_ms: NOW,
  });

/** The feed settings mid-contest, with results public and no relay set. */
export const feeds = (over: Partial<FeedSettings> = {}): FeedSettings => ({
  relay_url: null,
  tokens_enforced: false,
  screens_while_held: false,
  small_copies: false,
  results: 'open',
  hold: 'never',
  started: true,
  ended: false,
  ...over,
});

/**
 * A PNG of `width`×`height` whose pixel at (x, y) is `paint(x, y)`, so a
 * check serves pictures without files in the repo. A fourth value is the
 * pixel's alpha: a picture that paints one anywhere has an alpha channel.
 */
export function png(
  width: number,
  height: number,
  paint: (
    x: number,
    y: number,
  ) => [number, number, number] | [number, number, number, number],
): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(data.length, 0);
    head.write(type, 4, 'ascii');
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), data])), 0);
    return Buffer.concat([head, data, crc]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header[8] = 8; // bit depth
  const pixels = Array.from({ length: height }, (_, y) =>
    Array.from({ length: width }, (_, x) => paint(x, y)),
  );
  const alpha = pixels.some((row) => row.some((pixel) => pixel.length === 4));
  const channels = alpha ? 4 : 3;
  header[9] = alpha ? 6 : 2; // truecolour, with alpha or without
  const raw = Buffer.alloc((width * channels + 1) * height);
  for (let y = 0; y < height; y++) {
    const row = y * (width * channels + 1);
    for (let x = 0; x < width; x++) {
      const [r, g, b, a = 255] = pixels[y]![x]!;
      const at = row + 1 + x * channels;
      raw[at] = r;
      raw[at + 1] = g;
      raw[at + 2] = b;
      if (alpha) raw[at + 3] = a;
    }
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

/** A school seal: a coloured ring on white. */
export const LOGO = png(128, 128, (x, y) => {
  const d = Math.hypot(x - 63.5, y - 63.5);
  if (d > 60) return [255, 255, 255];
  if (d > 50) return [102, 8, 116];
  if (d > 44) return [255, 255, 255];
  return d > 20 ? [148, 70, 160] : [255, 255, 255];
});

/** A sponsor's logo cut out of its picture: a light ring on nothing. */
export const CUTOUT = png(128, 128, (x, y) => {
  const d = Math.hypot(x - 63.5, y - 63.5);
  return d < 56 && d > 30 ? [236, 232, 250, 255] : [0, 0, 0, 0];
});

/** A dark logo cut out of its picture: a navy ring on nothing. */
export const DARK_CUTOUT = png(128, 128, (x, y) => {
  const d = Math.hypot(x - 63.5, y - 63.5);
  return d < 56 && d > 30 ? [20, 24, 40, 255] : [0, 0, 0, 0];
});

/** A sponsor's logo on a navy ground of its own. */
export const ON_NAVY = png(160, 96, (x, y) =>
  Math.hypot(x - 80, y - 48) < 30 ? [255, 255, 255] : [16, 32, 96],
);

/** A team photo: a wall, three figures and a desk, in flat tones. */
export const PHOTO = png(320, 180, (x, y) => {
  if (y > 140) return [92, 72, 58];
  for (const cx of [100, 160, 220]) {
    if (Math.hypot(x - cx, y - 70) < 16) return [222, 190, 160];
    if (Math.abs(x - cx) < 26 && y > 88) return [40, 60, 98];
  }
  return [196, 204, 212];
});

/**
 * Serves the board's team pictures to reads that carry `key`, refusing the
 * rest as the server does, and records each read's hash. `fail` names
 * hashes that answer 503.
 */
export async function servePictures(
  page: Page,
  key: string,
  fail: Set<string> = new Set(),
) {
  const reads: { hash: string; keyed: boolean }[] = [];
  await page.route(/\/api\/v1\/contests\/1\/team-images\/[^/]+$/, (route) => {
    const request = route.request();
    const hash = new URL(request.url()).pathname.split('/').pop()!;
    const keyed = request.headers()['x-broadcast-key'] === key;
    reads.push({ hash, keyed });
    if (!keyed) return route.fulfill({ status: 403, json: {} });
    if (fail.has(hash)) return route.fulfill({ status: 503, json: {} });
    return route.fulfill({
      body: hash.startsWith('photo') ? PHOTO : LOGO,
      contentType: 'image/png',
      headers: { 'cache-control': 'private, max-age=31536000, immutable' },
    });
  });
  return reads;
}

/**
 * The awards ceremony as the feed serves it: the frozen board, the bottom
 * `placed` teams' places final, and the presenter on `focus`. Rows whose
 * place is not final carry no rank.
 */
export function ceremony({
  started = true,
  placed = 0,
  focus,
}: {
  started?: boolean;
  placed?: number;
  focus?: { user_id: number; moment: string; problem?: number };
} = {}) {
  const frozen = board(true);
  const rows = frozen.rows.map((row, i) => {
    const final = i >= frozen.rows.length - placed;
    // Every row stands somewhere; only a placed row's rank is final.
    const { rank, ...rest } = row;
    return final
      ? { ...rest, rank, position: rank }
      : { ...rest, position: rank };
  });
  return {
    started,
    ended: false,
    problems: frozen.problems,
    rows,
    ...(focus ? { focus } : {}),
  };
}

/** Where the setup page reads the relay and every team's feeds. */
export const RELAY = SHOW.replace(/\/show$/, '/relay/feeds');

/**
 * The relay as a 200-team final shows it mid-contest, failures first as
 * studio sorts them: three teams with a feed down, five never seen, the
 * rest up, with the long names the board has.
 */
export function relayStatus(heard: number | null = 1.2): RelayStatus {
  const rows = board(false, { extreme: true }).rows;
  const up = (kbps: number): FeedStatus => ({ state: 'up', readers: 2, kbps });
  const none = (state: 'down' | 'never'): FeedStatus => ({
    state,
    readers: 0,
    kbps: null,
  });
  const teams = rows
    .map((row, i) => ({
      user_id: row.user_id,
      username: row.username,
      display_name: row.display_name,
      room: `Hall ${String.fromCharCode(65 + Math.floor(i / 50))}`,
      seat: String((i % 50) + 1).padStart(2, '0'),
      cam:
        i < 3 ? none('down') : i < 8 ? none('never') : up(1800 + (i % 7) * 40),
      screen:
        i === 1 ? none('down') : i < 8 ? none('never') : up(900 + (i % 5) * 30),
    }))
    .map((team, i) => ({
      ...team,
      cam_thumb: team.cam,
      // Team 9's screen copy dropped while its full screen feed runs.
      screen_thumb: i === 8 ? none('down') : team.screen,
    }));
  const feedsUp = teams
    .flatMap((team) => [team.cam, team.screen])
    .filter((feed) => feed.state === 'up').length;
  return {
    heard_secs_ago: heard,
    addresses: ['http://10.0.0.5:8889', 'http://192.168.8.20:8889'],
    up: feedsUp,
    expected: teams.length * 2,
    teams,
  };
}

export const CAPTURE = SHOW.replace(/\/show$/, '/capture');

/**
 * A contest's capture machines at size: every team of the extreme board,
 * one machine each, with two unassigned, two silent, one stopped, one with
 * only its screen, one with neither feed, one enrolled again, and a long
 * hostname.
 */
export const CODE = '7K3M-Q9TD-2XWB';

export function capture({
  paused = false,
  code = CODE,
  guessing = false,
}: {
  paused?: boolean;
  code?: string | null;
  guessing?: boolean;
} = {}): CaptureView {
  const rows = board(false, { extreme: true }).rows;
  const teams = rows.map((row, i) => ({
    user_id: row.user_id,
    username: row.username,
    display_name: row.display_name,
    room: `Hall ${String.fromCharCode(65 + Math.floor(i / 50))}`,
    seat: String((i % 50) + 1).padStart(2, '0'),
  }));
  const report = (
    cam: boolean,
    screen: boolean,
    error: string | null,
  ): AgentReport => ({
    cameras: ['Logitech HD Pro Webcam C920 (046d:082d) on the front USB port'],
    screen: true,
    wayland: false,
    cam_running: cam,
    screen_running: screen,
    replay_secs: null,
    hostname: '',
    restarts: error ? 4 : 0,
    last_error: error,
    version: '0.1.0',
    no_tee: false,
    copy_lost: [],
    hub: false,
    fallback: null,
    no_meter: false,
    activity: null,
    rates: [],
    cpu_busy: null,
  });
  const agents = teams.map((team, i): AgentView => {
    const hostname =
      i === 4
        ? 'lab-hall-a-row-12-seat-05-workstation.contest.example.internal'
        : `lab-${team.room.slice(-1).toLowerCase()}-${team.seat}`;
    const assigned = i >= 2;
    const silent = i === 2 || i === 3;
    return {
      id: i + 1,
      hostname,
      user_id: assigned ? team.user_id : null,
      username: assigned ? team.username : null,
      display_name: assigned ? team.display_name : null,
      room: assigned ? team.room : null,
      seat: assigned ? team.seat : null,
      stopped: i === 5,
      reenrolled: i === 9,
      identity_changed: false,
      plan_team: null,
      plan_machine: null,
      seen_secs_ago: i === 2 ? null : silent ? 74.6 : 3.2,
      report:
        i === 2
          ? null
          : i === 6
            ? report(
                false,
                true,
                'v4l2: /dev/video0: Device or resource busy; another program holds the webcam',
              )
            : i === 7
              ? {
                  ...report(
                    false,
                    false,
                    'the desktop runs on Wayland, which hides the screen: sign in to an Xorg session',
                  ),
                  screen: false,
                  wayland: true,
                }
              : i === 12
                ? {
                    ...report(true, true, null),
                    rates: [
                      { feed: 'cam', fps: 9.8, want: 30 },
                      { feed: 'screen', fps: 5, want: 5 },
                    ],
                    cpu_busy: 0.99,
                  }
                : i === 13
                  ? {
                      ...report(true, true, null),
                      rates: [
                        { feed: 'cam', fps: 30, want: 30 },
                        { feed: 'screen', fps: 1.6, want: 5 },
                      ],
                      cpu_busy: 0.21,
                    }
                  : report(true, true, null),
    };
  });
  return {
    code,
    code_expires_in_secs: code ? 86_000 : null,
    paused,
    after_end: false,
    over: false,
    thumbs: true,
    activity: false,
    on_demand: false,
    started: true,
    guessing,
    agents,
    teams,
  };
}

/** Bilibili danmaku: off unless a check turns it on. */
export const DANMAKU = SHOW.replace(/\/show$/, '/danmaku');

export function danmaku(over: Partial<Danmaku> = {}): Danmaku {
  return {
    enabled: false,
    has_token: false,
    agent: null,
    lost: false,
    seen_at_ms: null,
    messages: [],
    ...over,
  };
}

export const RECORDING = SHOW.replace(/\/show$/, '/recording');
export const NOTICE = SHOW.replace(/\/show$/, '/recording/notice');

const HOUR_MS = 3_600_000;

/**
 * The contest's recording as the setup page reads it: off, as staff chose,
 * for the 200 machines of the extreme board, with the relay's disk
 * reported.
 */
export function recording(over: Partial<RecordingView> = {}): RecordingView {
  const now = NOW;
  const perHour = (kbps: number) => ((kbps * 1000) / 8) * 200 * 3600;
  return {
    mode: 'off',
    chosen: true,
    retention_days: 30,
    keep_minutes: 30 * 24 * 60,
    window_start_ms: now - HOUR_MS,
    window_end_ms: now + 5 * HOUR_MS,
    in_window: true,
    recording_webcams: false,
    recording_screens: false,
    stopped_for_space: false,
    machines: 200,
    activity: false,
    estimates: {
      // The last 10 minutes and one segment.
      replays: (perHour(1_000) * 660) / 3600,
      webcams: perHour(1_000) * 6,
      screens: perHour(1_500) * 6,
      both: perHour(2_500) * 6,
    },
    disk: {
      free_bytes: 3.2e12,
      total_bytes: 4e12,
      recorded_bytes: 0,
    },
    relay_heard_secs_ago: 1,
    due_ms: null,
    overdue: false,
    delete_pending: false,
    left_on: [],
    deleted_ms: null,
    deleted_by: null,
    now_ms: now,
    playbacks: [],
    ...over,
  };
}

/**
 * `rows` with the row at `from` moved to `to` by the result that moved it:
 * it takes the figures and cells of the row it lands above, a minute ahead
 * of it, and its rank and position where that row has them; the rows it
 * passes each drop one place.
 */
export function climbed<
  T extends {
    rank?: number;
    position?: number;
    solved?: number;
    penalty_minutes?: number;
    cells: unknown[];
  },
>(rows: T[], from: number, to: number): T[] {
  const next = rows.slice();
  const [row] = next.splice(from, 1);
  const below = rows[to]!;
  next.splice(to, 0, {
    ...row!,
    solved: below.solved,
    penalty_minutes: (below.penalty_minutes ?? 1) - 1,
    cells: below.cells,
    ...(below.rank !== undefined ? { rank: below.rank } : {}),
    ...(below.position !== undefined ? { position: below.position } : {}),
  });
  return next.map((r, i) =>
    i > to && i <= from
      ? {
          ...r,
          ...(r.rank !== undefined ? { rank: r.rank + 1 } : {}),
          ...(r.position !== undefined ? { position: r.position + 1 } : {}),
        }
      : r,
  );
}

/** A broadcast key of contest 1 as the server lists it. */
export const broadcastKey = (
  id: number,
  label: string,
  revoked = false,
  scope: BroadcastScope = 'overlay',
) => ({
  id,
  contest_id: 1,
  label,
  hint: `${id}abc`,
  scope,
  created_by: 'admin',
  created_at: '2026-06-01T09:00:00Z',
  revoked_at: revoked ? '2026-06-01T09:30:00Z' : null,
  last_used_at: null,
});
