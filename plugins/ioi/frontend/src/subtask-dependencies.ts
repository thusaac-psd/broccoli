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

/**
 * Points the dependencies on `from` at subtask `index`'s current name, once
 * its name field loses focus with `from` the name it had at focus. Renaming
 * per keystroke would let a half-typed name that matches another subtask
 * capture the dependency. A name another subtask still has keeps its
 * dependencies.
 */
export function renameDependencies<T extends DependentSubtask>(
  subtasks: T[],
  index: number,
  from: string,
): T[] {
  const to = subtasks[index]?.name;
  if (
    to === undefined ||
    to === from ||
    subtasks.some((s, i) => i !== index && s.name === from)
  ) {
    return subtasks;
  }
  return subtasks.map((subtask) =>
    subtask.depends_on.includes(from)
      ? {
          ...subtask,
          depends_on: subtask.depends_on.map((dep) =>
            dep === from ? to : dep,
          ),
        }
      : subtask,
  );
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
