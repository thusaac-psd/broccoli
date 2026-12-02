/** The results presentation page's route, as the manifest declares it. */
export const PRESENTATION_ROUTE = '/contests/:contestId/results-presentation';

export function presentationPath(contestId: number): string {
  return `/contests/${contestId}/results-presentation`;
}

export function scoreboardPath(contestId: number): string {
  return `/contests/${contestId}/rankings`;
}
