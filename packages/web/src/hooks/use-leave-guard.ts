import { useEffect } from 'react';
import { type Blocker, useBlocker } from 'react-router';

/**
 * Holds the page while `unsaved` is set: a navigation to another page or
 * search (a link, the browser's Back) is blocked until the blocker it
 * returns proceeds or resets, and closing or reloading the tab asks in the
 * browser's own words. `letThrough` allows navigations all the same, such as
 * the one a save makes; a function is asked at the moment of leaving, for a
 * handler that navigates before the page renders again.
 */
export function useLeaveGuard(
  unsaved: boolean,
  letThrough: boolean | (() => boolean) = false,
): Blocker {
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) =>
      unsaved &&
      !(typeof letThrough === 'function' ? letThrough() : letThrough) &&
      (currentLocation.pathname !== nextLocation.pathname ||
        currentLocation.search !== nextLocation.search),
  );
  useEffect(() => {
    if (!unsaved) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [unsaved]);
  return blocker;
}
