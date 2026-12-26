// Pure ranking-validation logic for the Ordering view. Mirrors
// `is_permutation_of` in plugins/codelink-bracket/src/ordering.rs exactly:
// same algorithm (sort both sides, compare), same definition of "valid"
// (every element of `group`, each exactly once; order of `group` itself is
// irrelevant). Kept in lockstep so a ranking the UI lets the player submit
// can never be one `record_order` on the server rejects.
//
// The backend rejects an invalid `order` with a 400 either way -- this
// module exists so the UI can refuse to even attempt the doomed request: a
// non-permutation must be unsubmittable, not merely rejected after a round
// trip.

/**
 * Whether `order` contains exactly the same values as `group`, each exactly
 * once. A length mismatch alone is enough to fail.
 */
export function isPermutationOf(
  order: readonly number[],
  group: readonly number[],
): boolean {
  if (order.length !== group.length) {
    return false;
  }
  const sortedOrder = [...order].sort((a, b) => a - b);
  const sortedGroup = [...group].sort((a, b) => a - b);
  return sortedOrder.every((value, index) => value === sortedGroup[index]);
}

/**
 * Whether the arrangement on screen is the one the server holds. `submitted`
 * is null until this player has sent one.
 */
export function isSubmittedOrder(
  order: readonly number[],
  submitted: readonly (number | null)[] | null,
): boolean {
  return (
    submitted !== null &&
    submitted.length === order.length &&
    order.every((id, index) => id === submitted[index])
  );
}

/**
 * Whether a ranking-in-progress is complete and valid enough to submit: it
 * must be a full-length permutation of the opponent's group. A partial
 * ranking cannot be submitted. Every problem must appear exactly once.
 */
export function canSubmitOrder(
  order: readonly number[],
  group: readonly (number | null)[],
): boolean {
  const resolvedGroup: number[] = [];
  for (const problemId of group) {
    if (problemId === null) {
      // The opponent's group is not fully visible to this viewer yet -- there
      // is nothing valid to rank against, regardless of what `order` contains.
      return false;
    }
    resolvedGroup.push(problemId);
  }
  return isPermutationOf(order, resolvedGroup);
}
