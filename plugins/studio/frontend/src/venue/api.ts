import { toRequestError, usePluginApi } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type { VenueItem } from './hello.ts';

/** A set of screens shown the same thing. */
export interface VenueGroup {
  /** `hall`, `lobby` and `teams` are the starting groups, named in the
      reader's language while `name` is empty. */
  id: string;
  name: string;
  item: VenueItem;
}

export interface VenuePlan {
  groups: VenueGroup[];
}

/** What a screen last said of itself. */
export interface ScreenReport {
  width: number;
  height: number;
  live: boolean;
  showing: string;
  fault: string | null;
}

/** A screen as the Screens page lists it: a waiting one has a code and no
    name. */
export interface VenueScreenRow {
  id: number;
  name: string | null;
  group: string | null;
  /** Its own item; absent to show its group's. */
  item: VenueItem | null;
  code: string | null;
  paired_at_ms: number | null;
  seen_at_ms: number;
  report: ScreenReport | null;
  /** The browser it runs in, as it names itself. */
  agent: string | null;
  key_id: number | null;
  /** Its key waits for it to pick it up. */
  key_waiting: boolean;
}

export interface Venue {
  version: number;
  plan: VenuePlan;
  screens: VenueScreenRow[];
}

/** The most screens waiting to be paired at once, as the studio keeps. */
export const WAITING_MAX = 30;

/** The venue routes, for staff. */
export function useVenueApi(contestId: number) {
  const api = usePluginApi('studio');
  return useMemo(() => {
    const venue = `/api/plugins/studio/contests/${contestId}/venue`;
    const send = async <T>(
      method: 'POST' | 'PUT' | 'DELETE',
      path: string,
      body?: unknown,
    ): Promise<T> => {
      const response = await api.fetch(path, {
        method,
        headers: { 'Content-Type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      if (!response.ok) throw await toRequestError(response);
      return (await response.json()) as T;
    };
    return {
      read: () => api.get<Venue>(venue),
      /** Saves the groups over the version read; refused with
          `VENUE_CHANGED` when someone saved since. */
      savePlan: (version: number, plan: VenuePlan) =>
        send<{ version: number; plan: VenuePlan }>('PUT', venue, {
          version,
          plan,
        }),
      /** Pairs the screen showing `code`, leaving it display key `key`. */
      pair: (pairing: {
        code: string;
        name: string;
        group: string;
        key: string;
        key_id: number;
      }) => send<{ id: number }>('POST', `${venue}/pair`, pairing),
      update: (
        id: number,
        name: string,
        group: string,
        item: VenueItem | null,
      ) => send<object>('PUT', `${venue}/screens/${id}`, { name, group, item }),
      identify: (id: number) =>
        send<object>('POST', `${venue}/screens/${id}/identify`),
      /** Forgets a screen; the id of the key made for it, to revoke. */
      forget: (id: number) =>
        send<{ key_id: number | null }>('DELETE', `${venue}/screens/${id}`),
      clearWaiting: () =>
        send<{ cleared: number }>('POST', `${venue}/waiting/clear`),
    };
  }, [api, contestId]);
}
