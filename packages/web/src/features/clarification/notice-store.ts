import { useSyncExternalStore } from 'react';

import {
  mergeNoticeRecord,
  type NoticeRecord,
  type NoticeUpdate,
} from './notices.ts';

// What a viewer has been shown of a contest's clarifications is a per-browser
// convenience: kept in localStorage so a reload neither tells a notice again
// nor clears the badge, and in memory when storage is unavailable (a private
// window, blocked site data), where it lasts as long as the tab. Tabs share
// it: each adds to what is stored and takes in what the others add.

const RECORD_PREFIX = 'broccoli-clarification-notices:';
const memory = new Map<string, NoticeRecord>();
const recordListeners = new Set<() => void>();

function recordKey(contestId: number, viewerId: number | null): string {
  return `${RECORD_PREFIX}${contestId}:${viewerId ?? 'guest'}`;
}

function isRecord(value: unknown): value is NoticeRecord {
  if (typeof value !== 'object' || value === null) return false;
  const { seen, told } = value as Record<string, unknown>;
  const strings = (list: unknown) =>
    Array.isArray(list) && list.every((item) => typeof item === 'string');
  return strings(seen) && strings(told);
}

function parseRecord(stored: string | null): NoticeRecord | null {
  try {
    const parsed: unknown = stored === null ? null : JSON.parse(stored);
    return isRecord(parsed) ? parsed : null;
  } catch {
    // A record this tab cannot read starts over as a first visit: the worst
    // it costs is a notice counted on the badge again.
    return null;
  }
}

function storedRecord(key: string): NoticeRecord | null {
  try {
    return parseRecord(localStorage.getItem(key));
  } catch {
    // Storage is unavailable: the record lives in memory only.
    return null;
  }
}

/** Keeps `update` in this tab's copy; whether that changed it. */
function remember(key: string, update: NoticeUpdate): boolean {
  const held = memory.get(key) ?? null;
  const next = mergeNoticeRecord(held, update);
  if (next === held) return false;
  memory.set(key, next);
  return true;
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
  const stored = storedRecord(key);
  if (stored) memory.set(key, stored);
  return stored;
}

/** Adds `update` to the record, on top of what other tabs stored. */
export function addToNoticeRecord(
  contestId: number,
  viewerId: number | null,
  update: NoticeUpdate,
): void {
  const key = recordKey(contestId, viewerId);
  const stored = storedRecord(key);
  const heard = stored ? remember(key, stored) : false;
  const added = remember(key, update);
  const record = memory.get(key);
  if (record && mergeNoticeRecord(stored, record) !== stored) {
    try {
      localStorage.setItem(key, JSON.stringify(record));
    } catch {
      // Storage is unavailable or full: the record lives in memory only.
    }
  }
  if (heard || added) recordListeners.forEach((listener) => listener());
}

function onOtherTab(event: StorageEvent): void {
  if (!event.key?.startsWith(RECORD_PREFIX)) return;
  const stored = parseRecord(event.newValue);
  if (stored && remember(event.key, stored)) {
    recordListeners.forEach((listener) => listener());
  }
}

function subscribeRecords(listener: () => void): () => void {
  if (recordListeners.size === 0) {
    window.addEventListener('storage', onOtherTab);
  }
  recordListeners.add(listener);
  return () => {
    recordListeners.delete(listener);
    if (recordListeners.size === 0) {
      window.removeEventListener('storage', onOtherTab);
    }
  };
}

/** `loadNoticeRecord`, following every change, another tab's too. */
export function useNoticeRecord(
  contestId: number,
  viewerId: number | null,
): NoticeRecord | null {
  return useSyncExternalStore(
    subscribeRecords,
    () => loadNoticeRecord(contestId, viewerId),
    () => null,
  );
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
