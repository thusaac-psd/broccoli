import type { MatchView } from '../types.ts';

/**
 * What the problem pages show a player of `match`: the problems the server
 * lets them open now, with their labels hidden except while they rank the
 * opponent's.
 */
export function matchPresentation(match: MatchView | undefined) {
  return {
    hideLabels: match?.state !== 'ordering',
    allowedProblemIds: match?.viewer_problem_ids ?? [],
  };
}
