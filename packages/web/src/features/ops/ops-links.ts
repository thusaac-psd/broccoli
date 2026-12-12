import { type LogNode, logNodeParam } from './log-node.ts';

/** The page every link into the operations view goes to. */
const OPS = '/admin/system';

/** Which part of the queue a link opens. */
export type QueuePhaseParam = 'waiting' | 'running';

/** The URL parameters each tab reads, so leaving a tab drops its own. */
export const TAB_PARAMS = {
  queue: ['q', 'phase', 'problem'],
  logs: ['node'],
} as const;

/** The queue tab, filtered: a search (`#id` for one submission), a phase
 * and one problem. */
export function queueHref(filter: {
  q?: string;
  phase?: QueuePhaseParam;
  problem?: number | null;
}): string {
  const params = new URLSearchParams({ tab: 'queue' });
  if (filter.q) params.set('q', filter.q);
  if (filter.phase && filter.phase !== 'waiting')
    params.set('phase', filter.phase);
  if (filter.problem != null) params.set('problem', String(filter.problem));
  return `${OPS}?${params}`;
}

/** The logs tab, reading `node`'s log. */
export function logsHref(node: LogNode): string {
  const params = new URLSearchParams({ tab: 'logs', node: logNodeParam(node) });
  return `${OPS}?${params}`;
}
