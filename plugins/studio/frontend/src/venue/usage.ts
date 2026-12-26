import type { Venue, VenueItem, VenueScreen } from '../contract.gen.ts';

/** A screen unheard this long is silent, as Operations counts it. */
export const SILENT_MS = 30_000;

/** The slate an item shows, or null for anything else. */
export function slateOf(item: VenueItem): number | null {
  if (item.kind !== 'shot' || item.shot.scene !== 'slate') return null;
  const id = Number(item.shot.params?.slate);
  return Number.isInteger(id) ? id : null;
}

/** What a paired screen shows, as the server resolves it: its own item, else
    its group's, else Program. */
function shownOn(venue: Venue, screen: VenueScreen): VenueItem {
  return (
    screen.item ??
    venue.plan.groups.find((group) => group.id === screen.group)?.item ?? {
      kind: 'program',
    }
  );
}

/** How many paired screens show slate `id`, by their own choice or their
    group's. */
export function screensShowing(venue: Venue, id: number): number {
  return venue.screens.filter(
    (screen) => screen.name && slateOf(shownOn(venue, screen)) === id,
  ).length;
}
