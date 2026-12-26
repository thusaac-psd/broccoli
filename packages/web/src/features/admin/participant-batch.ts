import type { ApiSchemas } from '@broccoli/web-sdk/api';

import { isUsernameHeader } from '../user-management/lib/bulk-users.ts';
import {
  newSeatingIssues,
  readSeating,
  type SeatedTeam,
  type Seating,
} from './seat-plan.ts';

export type BatchAction = ApiSchemas['ParticipantBatchAction'];
export type BatchActionKind = BatchAction['kind'];
export type BatchTargets = ApiSchemas['ParticipantBatchTargets'];
export type BatchResult = ApiSchemas['ParticipantBatchResponse'];
export type BatchSummary = ApiSchemas['ParticipantBatchSummary'];
export type BatchKeptReason = ApiSchemas['ParticipantBatchKeptReason'];
export type Placement = ApiSchemas['ParticipantPlacement'];

/**
 * The usernames in pasted text: one or more per line, separated by spaces,
 * or the first column of a CSV (comma, semicolon or tab separated). A
 * header line naming the usernames is skipped. Each name is kept once, first
 * spelling first.
 */
export function parseUsernameList(text: string): string[] {
  const seen = new Set<string>();
  const names: string[] = [];
  const lines = text.replace(/^\uFEFF/, '').split(/\r?\n/);
  lines.forEach((line, index) => {
    const first = line.split(/[,;\t]/)[0]?.trim() ?? '';
    if (index === 0 && isUsernameHeader(first)) return;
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

/**
 * What the seating gets wrong once `result` is made that it does not now: a
 * team it enrols counts where it is put, and one it removes frees its seat.
 */
export function clashesMade(
  participants: readonly SeatedTeam[],
  result: BatchResult,
): Seating {
  const changes = new Map(result.changes.map((c) => [c.username, c]));
  const after = participants.flatMap((p): SeatedTeam[] => {
    const change = changes.get(p.username);
    if (!change) return [p];
    changes.delete(p.username);
    return change.after ? [{ ...p, ...change.after }] : [];
  });
  for (const { username, display_name, after: place } of changes.values()) {
    if (place) after.push({ username, display_name, ...place });
  }
  return newSeatingIssues(readSeating(participants), readSeating(after));
}
