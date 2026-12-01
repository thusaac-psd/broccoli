import { useSyncExternalStore } from 'react';

import type { NoticeRecord } from './notices';

// What a viewer has been shown of a contest's clarifications is a per-browser
// convenience: kept in localStorage so a reload neither toasts a notice again
// nor clears the badge, and in memory when storage is unavailable (a private
// window, blocked site data), where it lasts as long as the tab.

const memory = new Map<string, NoticeRecord>();

function recordKey(contestId: number, viewerId: number | null): string {
  return `broccoli-clarification-notices:${contestId}:${viewerId ?? 'guest'}`;
}

function isRecord(value: unknown): value is NoticeRecord {
  if (typeof value !== 'object' || value === null) return false;
  const { seen, toasted } = value as Record<string, unknown>;
  const strings = (list: unknown) =>
    Array.isArray(list) && list.every((item) => typeof item === 'string');
  return strings(seen) && strings(toasted);
}

/**
 * What the viewer has been shown of contest `contestId`, or `null` when this
 * browser has no record of it yet (a first visit).
 */
export function loadNoticeRecord(
  contestId: number,
  viewerId: number | null,
): NoticeRecord | null {
  const key = recordKey(contestId, viewerId);
  const held = memory.get(key);
  if (held) return held;
  let stored: string | null = null;
  try {
    stored = localStorage.getItem(key);
  } catch {
    // Storage is unavailable: the record lives in memory only.
  }
  let parsed: unknown = null;
  try {
    parsed = stored === null ? null : JSON.parse(stored);
  } catch {
    // A record this tab cannot read starts over as a first visit: the worst
    // it costs is a notice counted on the badge again.
  }
  if (!isRecord(parsed)) return null;
  memory.set(key, parsed);
  return parsed;
}

export function saveNoticeRecord(
  contestId: number,
  viewerId: number | null,
  record: NoticeRecord,
): void {
  const key = recordKey(contestId, viewerId);
  memory.set(key, record);
  try {
    localStorage.setItem(key, JSON.stringify(record));
  } catch {
    // Storage is unavailable or full: the record lives in memory only.
  }
}

// How many notices of each contest the Q&A page has not shown, published by
// the contest layout's poll and read by the sidebar's Q&A badge.

const unseenCounts = new Map<number, number>();
const listeners = new Set<() => void>();

export function publishUnseenCount(contestId: number, count: number): void {
  if ((unseenCounts.get(contestId) ?? 0) === count) return;
  unseenCounts.set(contestId, count);
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Notices of contest `contestId` the Q&A page has not shown (0 when none). */
export function useUnseenNoticeCount(contestId: number | null): number {
  return useSyncExternalStore(
    subscribe,
    () => (contestId === null ? 0 : (unseenCounts.get(contestId) ?? 0)),
    () => 0,
  );
}

/**
 * Notices the Q&A page has not shown, across the contests whose layout is
 * mounted (one at a time), for a badge that sits outside any one contest,
 * such as the phone's menu button.
 */
export function useUnseenNoticeTotal(): number {
  return useSyncExternalStore(
    subscribe,
    () => {
      let total = 0;
      unseenCounts.forEach((count) => {
        total += count;
      });
      return total;
    },
    () => 0,
  );
}
