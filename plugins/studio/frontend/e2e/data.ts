// A finals board as the overlays' browser checks see it: 200 teams and 13
// problems in the contest-neutral feed shapes, with the long names a real
// board has, so every scene is checked against them.
import { CONTEST_TYPE, NOW } from '../../../../packages/web/e2e/api';

export const FEED = `/p/${CONTEST_TYPE}/api/plugins/${CONTEST_TYPE}/contests/1`;
export const SHOW = '/p/studio/api/plugins/studio/contests/1/show';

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

/** A number from `seed`, the same on every run. */
const pick = (seed: number, n: number) => ((seed * 2654435761) >>> 0) % n;

export interface Cell {
  status: 'untried' | 'solved' | 'partial' | 'rejected' | 'pending';
  first_solve?: boolean;
  rejected?: number;
  pending?: number;
  solved_minute?: number;
}

/** The board at the freeze, or live when `heldBack` is false. */
export function board(heldBack: boolean) {
  const rows = Array.from({ length: 200 }, (_, i) => {
    const solvedCount = Math.max(0, 11 - Math.floor(i / 20) - pick(i, 2));
    const cells: Cell[] = LABELS.map((_, j) => {
      const seed = i * 31 + j * 7 + 1;
      // The easier problems first: a team solves its first `solvedCount`
      // in a shuffled order.
      if ((j + pick(i, 3)) % 13 < solvedCount) {
        const rejected = pick(seed, 5) === 0 ? pick(seed, 3) + 1 : 0;
        return {
          status: 'solved',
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
      if (pick(seed, 6) === 0)
        return { status: 'rejected', rejected: 1 + pick(seed, 4) };
      return { status: 'untried' };
    });
    const solved = cells.filter((cell) => cell.status === 'solved').length;
    return {
      rank: i + 1,
      user_id: 1000 + i,
      username: `team${String(i + 1).padStart(3, '0')}`,
      display_name:
        i < NAMES.length ? NAMES[i] : `第 ${i + 1} 队 · Team ${i + 1}`,
      solved,
      penalty_minutes: solved ? 600 + i * 37 + pick(i, 90) : 0,
      cells,
    };
  });
  return {
    held_back: heldBack,
    holds_from_seconds: 240 * 60,
    full: true,
    problems: LABELS.map((label, j) => ({ id: 100 + j, label })),
    rows,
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
      };
      if (heldBack || i === 0) return { ...base, status: 'pending' };
      return {
        ...base,
        status: 'judged',
        accepted: verdict === 'Accepted',
        verdict,
        first_solve: i === 1,
      };
    }),
  };
}

/** A show of version `version` with `scene` on air. */
export function show(
  scene: string,
  params: Record<string, unknown> = {},
  version = 1,
) {
  return {
    version,
    program: { scene, params },
    preview: { scene: 'blank', params: {} },
    previous: null,
    held: false,
    changed_at_ms: NOW,
  };
}
