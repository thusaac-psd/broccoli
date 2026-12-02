/** A subtask as the editor holds it, as far as its dependencies go. */
export interface DependentSubtask {
  name: string;
  depends_on: string[];
}

/** Adds `name` to subtask `index`'s dependencies, or takes it out. */
export function toggleDependency<T extends DependentSubtask>(
  subtasks: T[],
  index: number,
  name: string,
): T[] {
  return subtasks.map((subtask, i) => {
    if (i !== index) return subtask;
    const depends_on = subtask.depends_on.includes(name)
      ? subtask.depends_on.filter((dep) => dep !== name)
      : [...subtask.depends_on, name];
    return { ...subtask, depends_on };
  });
}

/** Renames subtask `index`, and every dependency on it with it. */
export function renameSubtask<T extends DependentSubtask>(
  subtasks: T[],
  index: number,
  name: string,
): T[] {
  const old = subtasks[index]?.name;
  const stillNamed = subtasks.some((s, i) => i !== index && s.name === old);
  return subtasks.map((subtask, i) => {
    if (i === index) return { ...subtask, name };
    if (stillNamed || old === undefined || !subtask.depends_on.includes(old))
      return subtask;
    return {
      ...subtask,
      depends_on: subtask.depends_on.map((dep) => (dep === old ? name : dep)),
    };
  });
}

/** Removes subtask `index`, and every dependency on it with it. */
export function removeSubtask<T extends DependentSubtask>(
  subtasks: T[],
  index: number,
): T[] {
  const old = subtasks[index]?.name;
  const rest = subtasks.filter((_, i) => i !== index);
  if (old === undefined || rest.some((s) => s.name === old)) return rest;
  return rest.map((subtask) =>
    subtask.depends_on.includes(old)
      ? { ...subtask, depends_on: subtask.depends_on.filter((d) => d !== old) }
      : subtask,
  );
}
