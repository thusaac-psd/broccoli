import type {
  Balloon,
  BalloonState,
  Board,
  Item,
  Move,
  Outcome,
  Problem,
  Team,
} from '../types.ts';

/** One team's balloons that go to its desk together. */
export interface TeamCard {
  userId: number;
  team: Team | undefined;
  balloons: Balloon[];
  /** The earliest solve of the card, epoch seconds. */
  oldest: number;
}

const seatCollator = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: 'base',
});

/**
 * Seats and rooms in the order a runner walks them: numbers by value, so
 * B2 comes before B10, and a missing one last.
 */
export function compareSeats(
  a: string | null | undefined,
  b: string | null | undefined,
): number {
  if (!a && !b) return 0;
  if (!a) return 1;
  if (!b) return -1;
  return seatCollator.compare(a, b);
}

export function sameItem(a: Item, b: Item): boolean {
  return a.user_id === b.user_id && a.problem_id === b.problem_id;
}

export function itemOf(balloon: Balloon): Item {
  return { user_id: balloon.user_id, problem_id: balloon.problem_id };
}

/**
 * The cards of the balloons `keep` picks, one per team. `order` is `oldest`
 * (the queue: whoever waited longest first) or `seat` (what a runner holds:
 * room by room, seat by seat, the way they walk).
 */
export function teamCards(
  board: Board,
  keep: (balloon: Balloon) => boolean,
  order: 'oldest' | 'seat',
): TeamCard[] {
  const cards = new Map<number, TeamCard>();
  for (const balloon of board.active) {
    if (!keep(balloon)) continue;
    let card = cards.get(balloon.user_id);
    if (!card) {
      card = {
        userId: balloon.user_id,
        team: board.teams[String(balloon.user_id)],
        balloons: [],
        oldest: Number.POSITIVE_INFINITY,
      };
      cards.set(balloon.user_id, card);
    }
    card.balloons.push(balloon);
    card.oldest = Math.min(
      card.oldest,
      balloon.solved_at ?? Number.POSITIVE_INFINITY,
    );
  }
  const labelOf = problemLabels(board.problems);
  const list = [...cards.values()];
  for (const card of list) {
    card.balloons.sort((a, b) =>
      seatCollator.compare(
        labelOf.get(a.problem_id) ?? '',
        labelOf.get(b.problem_id) ?? '',
      ),
    );
  }
  if (order === 'oldest') {
    list.sort((a, b) => a.oldest - b.oldest || a.userId - b.userId);
  } else {
    list.sort(
      (a, b) =>
        compareSeats(a.team?.room, b.team?.room) ||
        compareSeats(a.team?.seat, b.team?.seat) ||
        a.userId - b.userId,
    );
  }
  return list;
}

/**
 * Whether `card` is the team a runner typed: `query` found, ignoring case,
 * in its seat, team name or username. A blank query matches every card.
 */
export function matchesCard(card: TeamCard, query: string): boolean {
  const q = query.trim().toLocaleLowerCase();
  if (!q) return true;
  const team = card.team;
  return [team?.seat, team?.display_name, team?.username].some(
    (field) => field?.toLocaleLowerCase().includes(q) ?? false,
  );
}

/** Cards grouped by room, rooms in walking order, keeping each room's order. */
export function byRoom(
  cards: TeamCard[],
): { room: string | null; cards: TeamCard[] }[] {
  const groups = new Map<string | null, TeamCard[]>();
  for (const card of cards) {
    const room = card.team?.room ?? null;
    const group = groups.get(room);
    if (group) group.push(card);
    else groups.set(room, [card]);
  }
  return [...groups.entries()]
    .sort(([a], [b]) => compareSeats(a, b))
    .map(([room, list]) => ({ room, cards: list }));
}

/** The rooms of the contest's seated teams, in walking order. */
export function roomsOf(board: Board): string[] {
  const rooms = new Set<string>();
  for (const team of Object.values(board.teams)) {
    if (team.room) rooms.add(team.room);
  }
  return [...rooms].sort(compareSeats);
}

export function problemLabels(problems: Problem[]): Map<number, string> {
  return new Map(problems.map((p) => [p.problem_id, p.label]));
}

/**
 * What a runner fetches from the balloon desk for `balloons`: each problem's
 * balloon, how many, in problem order.
 */
export function pickupList(
  balloons: Balloon[],
  problems: Problem[],
): { problem: Problem; count: number }[] {
  const counts = new Map<number, number>();
  for (const balloon of balloons) {
    counts.set(balloon.problem_id, (counts.get(balloon.problem_id) ?? 0) + 1);
  }
  return problems
    .filter((p) => counts.has(p.problem_id))
    .map((problem) => ({
      problem,
      count: counts.get(problem.problem_id) ?? 0,
    }));
}

/**
 * Problems that share a balloon color, each group in problem order: runners
 * tell those balloons apart by the label alone.
 */
export function colorClashes(problems: Problem[]): Problem[][] {
  const byColor = new Map<string, Problem[]>();
  for (const problem of problems) {
    if (!problem.color) continue;
    const key = problem.color.toLowerCase();
    const group = byColor.get(key);
    if (group) group.push(problem);
    else byColor.set(key, [problem]);
  }
  return [...byColor.values()].filter((group) => group.length > 1);
}

/** The state a balloon is in once a runner holds it, or none. */
function stateFrom(outcome: Outcome, previous: BalloonState): BalloonState {
  if (previous === 'revoked') return outcome.state ? 'revoked' : previous;
  if (outcome.state === 'claimed') return 'claimed';
  if (outcome.state === 'delivered') return 'delivered';
  return previous === 'held' ? 'held' : 'waiting';
}

/**
 * `board` with the server's word on where `outcomes` stand: a balloon handed
 * over leaves the queue for the delivered list and its team's balloons, and
 * one taken back returns. Revoked balloons no runner holds any more are gone.
 */
export function applyOutcomes(
  board: Board,
  outcomes: Outcome[],
  now: number,
): Board {
  if (outcomes.length === 0) return board;
  const all = [...board.active, ...board.recent_delivered];
  const find = (item: Item) => all.find((b) => sameItem(b, item));
  const active: Balloon[] = board.active.filter(
    (b) => !outcomes.some((o) => sameItem(o, b)),
  );
  let delivered = board.recent_delivered.filter(
    (b) => !outcomes.some((o) => sameItem(o, b)),
  );
  const byTeam: Record<string, number[]> = {};
  for (const [team, problems] of Object.entries(board.delivered_by_team)) {
    byTeam[team] = [...problems];
  }
  let deliveredCount = board.delivered_count;

  for (const outcome of outcomes) {
    const previous = find(outcome);
    if (!previous) continue;
    const state = stateFrom(outcome, previous.state);
    const balloon: Balloon = {
      ...previous,
      state,
      runner_id: outcome.runner_id,
      runner_name: outcome.runner_name,
      claimed_at:
        outcome.state && previous.claimed_at === null
          ? now
          : outcome.state
            ? previous.claimed_at
            : null,
      delivered_at:
        state === 'delivered' ? (previous.delivered_at ?? now) : null,
    };
    const key = String(outcome.user_id);
    const team = byTeam[key] ?? [];
    const had = team.includes(outcome.problem_id);
    if (state === 'delivered') {
      delivered = [balloon, ...delivered];
      if (!had) {
        byTeam[key] = [...team, outcome.problem_id];
        deliveredCount += 1;
      }
      continue;
    }
    if (had) {
      byTeam[key] = team.filter((p) => p !== outcome.problem_id);
      deliveredCount -= 1;
    }
    if (state === 'revoked' && !outcome.state) continue;
    active.push(balloon);
  }
  active.sort(
    (a, b) =>
      (a.solved_at ?? Number.POSITIVE_INFINITY) -
        (b.solved_at ?? Number.POSITIVE_INFINITY) ||
      a.user_id - b.user_id ||
      a.problem_id - b.problem_id,
  );
  return {
    ...board,
    active,
    recent_delivered: delivered,
    delivered_by_team: byTeam,
    delivered_count: deliveredCount,
  };
}

/**
 * What `move` does to `items` as runner `me` before the server answers, so a
 * tap shows at once; the server's outcomes replace it.
 */
export function expectedOutcomes(
  board: Board,
  move: Move,
  items: Item[],
  me: { id: number; name: string },
): Outcome[] {
  const all = [...board.active, ...board.recent_delivered];
  return items.flatMap((item): Outcome[] => {
    const balloon = all.find((b) => sameItem(b, item));
    if (!balloon) return [];
    const mine = { runner_id: me.id, runner_name: me.name };
    switch (move) {
      case 'claim':
        return balloon.state === 'waiting'
          ? [{ ...item, state: 'claimed', ...mine }]
          : [];
      case 'deliver':
        return balloon.state === 'waiting' || balloon.state === 'claimed'
          ? [{ ...item, state: 'delivered', ...mine }]
          : [];
      case 'release':
        return balloon.state === 'claimed'
          ? [{ ...item, state: null, runner_id: null, runner_name: null }]
          : [];
      case 'undeliver':
        return balloon.state === 'delivered'
          ? [{ ...item, state: 'claimed', ...mine }]
          : [];
      case 'retrieved':
        return balloon.state === 'revoked'
          ? [{ ...item, state: null, runner_id: null, runner_name: null }]
          : [];
    }
  });
}

/**
 * The balloons a move named that did not end where the runner meant them
 * to: another runner holds them or delivered them first.
 */
export function missedOutcomes(
  move: Move,
  outcomes: Outcome[],
  me: number,
): Outcome[] {
  return outcomes.filter((outcome) => {
    switch (move) {
      case 'claim':
        return !(outcome.state === 'claimed' && outcome.runner_id === me);
      case 'deliver':
        return outcome.state !== 'delivered' || outcome.runner_id !== me;
      case 'undeliver':
        return !(outcome.state === 'claimed' && outcome.runner_id === me);
      case 'release':
      case 'retrieved':
        return outcome.state !== null;
    }
  });
}
