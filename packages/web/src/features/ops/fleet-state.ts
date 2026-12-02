import type { FleetState } from '@/features/system/types';

/** What each state reads as, and its dot. */
export const STATE_LABEL = {
  offline: 'ops.workers.state.offline',
  refusing: 'ops.workers.state.refusing',
  stale: 'ops.workers.state.stale',
  busy: 'ops.workers.state.busy',
  idle: 'ops.workers.state.idle',
} as const satisfies Record<FleetState, string>;

export const STATE_DOT: Record<FleetState, string> = {
  offline: 'bg-destructive',
  refusing: 'bg-destructive',
  stale: 'bg-amber-500',
  busy: 'bg-primary',
  idle: 'bg-emerald-500',
};
