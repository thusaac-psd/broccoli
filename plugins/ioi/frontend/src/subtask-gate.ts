/**
 * What a gated subtask's result names: the subtasks it depends on, from the
 * problem's current subtask of the same name. `null` when the subtask was
 * not gated.
 */
export function gateDependencies(
  entry: { name: string; gated?: boolean },
  taskSubtasks: { name: string; depends_on?: string[] }[],
): string[] | null {
  if (!entry.gated) return null;
  return taskSubtasks.find((s) => s.name === entry.name)?.depends_on ?? [];
}
