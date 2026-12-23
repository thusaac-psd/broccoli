import type { Request } from '@playwright/test';

import { ErrorReply, NOW } from './api';

/** Who asked a mocked route, and when by the server's clock. */
export interface Asked {
  readonly at: number;
  readonly headers: Record<string, string>;
}

/** `request` as a mocked route is asked it, at `at` by the server's clock. */
export const askedBy = (request: Request, at = NOW): Asked => ({
  at,
  headers: request.headers(),
});

/**
 * What one viewer is served less than the fullest answer of a route: a
 * refusal, or the fields left out of it and those served blank, each by its
 * path (`problems[].title`; the empty path is the whole answer).
 */
export type Less =
  | { status: number; code: string }
  | { missing: string[]; blank: Record<string, unknown> };

/**
 * `answer` as the viewer `less` was recorded for is served it, so a check
 * writes one full answer and a page that asks as someone else gets what the
 * real server would give them.
 */
export function servedTo(less: Less | undefined, answer: () => unknown) {
  if (!less) return answer();
  if ('status' in less) {
    return new ErrorReply(less.status, { code: less.code, message: '' });
  }
  return Promise.resolve(answer()).then((full) => {
    if (full instanceof ErrorReply) return full;
    if ('' in less.blank) return less.blank[''];
    const served: unknown = structuredClone(full);
    for (const path of less.missing) {
      eachAt(served, path, (holder, name) => delete holder[name]);
    }
    for (const [path, value] of Object.entries(less.blank)) {
      eachAt(served, path, (holder, name) => {
        if (name in holder) holder[name] = value;
      });
    }
    return served;
  });
}

/** Calls `change` with each object holding the field `path` ends in. */
function eachAt(
  root: unknown,
  path: string,
  change: (holder: Record<string, unknown>, name: string) => void,
) {
  const steps = path.match(/[^.[\]]+|\[\]/g)!;
  const name = steps.pop()!;
  let holders = [root];
  for (const step of steps) {
    holders = holders.flatMap((holder) => {
      if (step === '[]') return Array.isArray(holder) ? (holder as []) : [];
      return isObject(holder) ? [holder[step]] : [];
    });
  }
  for (const holder of holders) if (isObject(holder)) change(holder, name);
}

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);
