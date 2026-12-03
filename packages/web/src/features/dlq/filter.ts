import type { ApiSchemas } from '@broccoli/web-sdk/api';

import type { DlqResolvedFilter } from './types.ts';

type ServerFilter = ApiSchemas['DlqFilter'];

/** The filter the list and the bulk actions take, with unset fields absent. */
export type DlqApiFilter = {
  [K in keyof ServerFilter]?: NonNullable<ServerFilter[K]>;
};

/**
 * The DLQ page's filters as the address holds them: every field a string,
 * empty when unset (`resolved` is `unresolved` unless the address says
 * otherwise), so a filtered view is a link an operator can share.
 */
export interface DlqFilterState {
  type: string;
  resolved: DlqResolvedFilter;
  errorCode: string;
  contestId: string;
  problemId: string;
  /** A `datetime-local` value in the viewer's time zone. */
  since: string;
  until: string;
}

const KEYS = {
  type: 'type',
  resolved: 'status',
  errorCode: 'error',
  contestId: 'contest',
  problemId: 'problem',
  since: 'since',
  until: 'until',
} as const satisfies Record<keyof DlqFilterState, string>;

const RESOLVED: readonly DlqResolvedFilter[] = [
  'unresolved',
  'all',
  'resolved',
];

/** The filters the address `params` holds. */
export function readDlqFilter(params: URLSearchParams): DlqFilterState {
  const resolved = params.get(KEYS.resolved);
  return {
    type: params.get(KEYS.type) ?? '',
    resolved: RESOLVED.find((r) => r === resolved) ?? 'unresolved',
    errorCode: params.get(KEYS.errorCode) ?? '',
    contestId: params.get(KEYS.contestId) ?? '',
    problemId: params.get(KEYS.problemId) ?? '',
    since: params.get(KEYS.since) ?? '',
    until: params.get(KEYS.until) ?? '',
  };
}

/** `params` with the filters set to `state`, others kept as they were. */
export function writeDlqFilter(
  params: URLSearchParams,
  state: DlqFilterState,
): URLSearchParams {
  const next = new URLSearchParams(params);
  for (const field of Object.keys(KEYS) as (keyof DlqFilterState)[]) {
    const value = state[field];
    const unset =
      value === '' || (field === 'resolved' && value === 'unresolved');
    if (unset) next.delete(KEYS[field]);
    else next.set(KEYS[field], value);
  }
  return next;
}

function id(text: string): number | undefined {
  const value = Number(text);
  return text.trim() !== '' && Number.isInteger(value) && value > 0
    ? value
    : undefined;
}

function instant(local: string): string | undefined {
  if (local === '') return undefined;
  const at = new Date(local);
  return Number.isNaN(at.getTime()) ? undefined : at.toISOString();
}

/**
 * The filter the server selects by, as the list and the bulk actions take
 * it: unset and unreadable fields left out.
 */
export function dlqApiFilter(state: DlqFilterState): DlqApiFilter {
  const filter: DlqApiFilter = {};
  if (state.type) filter.message_type = state.type;
  if (state.resolved !== 'all') filter.resolved = state.resolved === 'resolved';
  if (state.errorCode) filter.error_code = state.errorCode;
  const contest = id(state.contestId);
  if (contest !== undefined) filter.contest_id = contest;
  const problem = id(state.problemId);
  if (problem !== undefined) filter.problem_id = problem;
  const since = instant(state.since);
  if (since !== undefined) filter.failed_since = since;
  const until = instant(state.until);
  if (until !== undefined) filter.failed_until = until;
  return filter;
}

/**
 * Whether the list may offer every message `filter` matches to a bulk
 * action: it narrows by more than the status, and shows open messages
 * alone, as a bulk action on a filter takes only the open ones. So the
 * count the list shows is the count the action takes.
 */
export function picksAllMatching(filter: DlqApiFilter): boolean {
  return (
    filter.resolved === false &&
    Object.entries(filter).some(
      ([key, value]) => key !== 'resolved' && value != null,
    )
  );
}
