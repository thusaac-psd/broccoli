import type { MatchView } from '../types.ts';

/**
 * What the problem pages show a player of `match`: the problems the server
 * lets them open now, with their labels hidden except while they rank the
 * opponent's. Null, for no limit, once the contest is over and its problems
 * are open to all (`BracketView.problems_open`).
 */
export function matchPresentation(
  match: MatchView | undefined,
  problemsOpen: boolean,
) {
  if (problemsOpen) return null;
  return {
    hideLabels: match?.state !== 'ordering',
    allowedProblemIds: match?.viewer_problem_ids ?? [],
  };
}
