import { createContext, use } from 'react';

/**
 * Set inside a `Tooltip`, so an icon button that is already some tooltip's
 * trigger does not open a second one of its own.
 */
export const InTooltip = createContext(false);

/** The control is already inside a tooltip. */
export function useInTooltip() {
  return use(InTooltip);
}
