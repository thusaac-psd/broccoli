import type { Pair } from '../types.ts';

/** The other side of a pair, seen from one of its submissions. */
export interface Partner {
  submissionId: number;
  userId: number;
  username: string;
  displayName: string | null;
  /** When it was submitted, if the list read it. */
  at: string | undefined;
}

/**
 * The side of `pair` that is not `submissionId`. A pair is stored with its
 * contestants in id order, so either side can be the one asked about.
 */
export function partnerOf(pair: Pair, submissionId: number): Partner {
  return pair.left_submission === submissionId
    ? {
        submissionId: pair.right_submission,
        userId: pair.right_user,
        username: pair.right_username,
        displayName: pair.right_display_name,
        at: pair.right_at,
      }
    : {
        submissionId: pair.left_submission,
        userId: pair.left_user,
        username: pair.left_username,
        displayName: pair.left_display_name,
        at: pair.left_at,
      };
}

/** The side of `pair` that `userId` submitted, or the left when neither. */
export function ownSide(
  pair: Pair,
  userId: number,
): { submissionId: number; at: string | undefined } {
  return pair.right_user === userId
    ? { submissionId: pair.right_submission, at: pair.right_at }
    : { submissionId: pair.left_submission, at: pair.left_at };
}
