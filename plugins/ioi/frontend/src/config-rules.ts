import type { ScoringMode, TokenMode } from './types';

export function getConfiguredTokenMode(formValues: unknown): TokenMode {
  if (!formValues || typeof formValues !== 'object') {
    return 'none';
  }

  const tokens = (formValues as Record<string, unknown>).tokens;
  if (!tokens || typeof tokens !== 'object') {
    return 'none';
  }

  const mode = (tokens as Record<string, unknown>).mode;
  return mode === 'fixed_budget' || mode === 'regenerating' ? mode : 'none';
}

/** The scoring mode a contest that sets none runs by: the manifest schema's default. */
export const DEFAULT_SCORING_MODE: ScoringMode = 'sum_best_subtask';

export function getConfiguredScoringMode(formValues: unknown): ScoringMode {
  if (!formValues || typeof formValues !== 'object') {
    return DEFAULT_SCORING_MODE;
  }

  const scoringMode = (formValues as Record<string, unknown>).scoring_mode;
  return scoringMode === 'best_tokened_or_last' ||
    scoringMode === 'sum_best_subtask' ||
    scoringMode === 'max_submission'
    ? scoringMode
    : DEFAULT_SCORING_MODE;
}
