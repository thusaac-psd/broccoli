import { gateDependencies } from './subtask-gate.ts';
import type { SubtaskInfo, SubtaskScoreEntry } from './types';

export type DisplaySubtaskResult = {
  subtask: Omit<SubtaskInfo, 'depends_on'>;
  /** Null while what it scored is not known. */
  score: number | null;
  /** The subtasks it depends on, when one failed and it scored 0. */
  gatedBy?: string[] | null;
};

/** What stands for a score that is not known or is withheld. */
export const NO_SCORE = '—';

/** A score as every IOI view writes it: whole, or to two decimals. */
export function scoreText(score: number | null): string {
  if (score === null) return NO_SCORE;
  return score.toFixed(Number.isInteger(score) ? 0 : 2);
}

/**
 * The subtasks a result shows: the ones its judgement was scored with
 * (`subtaskScores`, stored when it was judged), each listing the members of
 * the problem's current subtask of the same name. Without those (it is still
 * being judged, or they could not be read), the problem's current subtasks,
 * their scores unknown.
 */
export function buildSubtaskResults({
  taskSubtasks,
  subtaskScores,
}: {
  taskSubtasks: SubtaskInfo[];
  subtaskScores: SubtaskScoreEntry[] | null | undefined;
}): DisplaySubtaskResult[] {
  if (!subtaskScores) {
    return taskSubtasks.map((subtask) => ({ subtask, score: null }));
  }
  return subtaskScores.map((entry) => ({
    subtask: {
      name: entry.name,
      scoring_method: entry.scoring_method,
      max_score: entry.max_score,
      test_cases: taskSubtasks.find((s) => s.name === entry.name)?.test_cases,
    },
    score: entry.score,
    gatedBy: gateDependencies(entry, taskSubtasks),
  }));
}
