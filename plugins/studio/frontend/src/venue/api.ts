import { usePluginRoutes } from '@broccoli/web-sdk/api';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useMemo } from 'react';

import type {
  PairScreen,
  Routes,
  Venue,
  VenueGroup,
  VenueItem,
  VenuePlan,
  VenueScreen,
} from '../contract.gen.ts';

export type { Venue, VenueGroup, VenuePlan, VenueScreen as VenueScreenRow };

/**
 * The name a screen reports under in the contest's list of sources: its id,
 * since the host takes only plain ASCII there and a screen's own name is
 * whatever staff typed. Pages show the name.
 */
export function venueSource(id: number): string {
  return `venue@${id}`;
}

const VENUE = '/api/plugins/studio/contests/{contest_id}/venue';

/** The venue routes, for staff. */
export function useVenueApi(contestId: number) {
  const routes = usePluginRoutes<Routes>('studio');
  return useMemo(() => {
    const path = { contest_id: contestId };
    const screen = (id: number) => ({ ...path, screen_id: id });
    return {
      read: () => routes.get(VENUE, { path }),
      /** Saves the groups over the version read; refused with
          `VENUE_CHANGED` when someone saved since. */
      savePlan: (version: number, plan: VenuePlan) =>
        routes.send('PUT', VENUE, { path, body: { version, plan } }),
      /** Pairs the screen showing `code`, leaving it display key `key`. */
      pair: (pairing: PairScreen) =>
        routes.send('POST', `${VENUE}/pair`, { path, body: pairing }),
      update: (
        id: number,
        name: string,
        group: string,
        item: VenueItem | null,
      ) =>
        routes.send('PUT', `${VENUE}/screens/{screen_id}`, {
          path: screen(id),
          body: { name, group, item },
        }),
      identify: (id: number) =>
        routes.send('POST', `${VENUE}/screens/{screen_id}/identify`, {
          path: screen(id),
        }),
      /** Forgets a screen; the id of the key made for it, to revoke. */
      forget: (id: number) =>
        routes.send('DELETE', `${VENUE}/screens/{screen_id}`, {
          path: screen(id),
        }),
      clearWaiting: () =>
        routes.send('POST', `${VENUE}/waiting/clear`, { path }),
    };
  }, [routes, contestId]);
}

/** The venue as staff read it, again every `pace` and on each change. */
export function useVenue(
  contestId: number,
  { pace, enabled = true }: { pace: number; enabled?: boolean },
) {
  const api = useVenueApi(contestId);
  return useLiveQuery<Venue>({
    queryKey: ['studio', String(contestId), 'venue'],
    queryFn: api.read,
    enabled,
    pace,
    live: {
      channel: contestChannel(contestId),
      topics: 'studio.venue',
      // How long each screen has been unheard moves with time.
      livePace: null,
    },
  });
}
