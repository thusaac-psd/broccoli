import type { ApiSchemas } from '@broccoli/web-sdk/api';

export type BatchAction = ApiSchemas['ParticipantBatchAction'];
export type BatchActionKind = BatchAction['kind'];
export type BatchTargets = ApiSchemas['ParticipantBatchTargets'];
export type BatchResult = ApiSchemas['ParticipantBatchResponse'];
export type BatchSummary = ApiSchemas['ParticipantBatchSummary'];
export type BatchKeptReason = ApiSchemas['ParticipantBatchKeptReason'];
export type Placement = ApiSchemas['ParticipantPlacement'];

export const BATCH_ACTIONS = [
  'enroll',
  'unenroll',
  'set_seat',
  'move_room',
] as const satisfies readonly BatchActionKind[];

/** The most usernames one batch names, as the server allows. */
export const BATCH_MAX = 10_000;

/**
 * The usernames in pasted text: one or more per line, separated by spaces,
 * or the first column of a CSV (comma, semicolon or tab separated). A
 * `username` header line is skipped. Each name is kept once, first
 * spelling first.
 */
export function parseUsernameList(text: string): string[] {
  const seen = new Set<string>();
  const names: string[] = [];
  const lines = text.split(/\r?\n/);
  lines.forEach((line, index) => {
    const first = line.split(/[,;\t]/)[0]?.trim() ?? '';
    if (index === 0 && first.toLowerCase() === 'username') return;
    for (const name of first.split(/\s+/)) {
      const key = name.toLowerCase();
      if (name && !seen.has(key)) {
        seen.add(key);
        names.push(name);
      }
    }
  });
  return names;
}

/** The action to send for `kind`, with its room and seat. */
export function batchAction(
  kind: BatchActionKind,
  room: string,
  seat: string,
): BatchAction {
  switch (kind) {
    case 'enroll':
    case 'unenroll':
      return { kind };
    case 'set_seat':
      return { kind, room, seat };
    case 'move_room':
      return { kind, room };
  }
}
