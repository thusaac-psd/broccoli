const isMac =
  typeof navigator !== 'undefined' &&
  /Mac|iP(hone|ad)/.test(navigator.platform);

/** The keys that open the search, as this machine's keyboard names them. */
export const SEARCH_KEYS = isMac ? '⌘K' : 'Ctrl K';

/** Whether a dialog the search would cover, and could lose, is open. */
const dialogOpen = () =>
  document.querySelector(
    '[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"]',
  ) !== null;

/**
 * Whether a key press opens the search. An editor that takes the keys for
 * itself has already handled the event.
 */
export function opensSearch(event: KeyboardEvent): boolean {
  return (
    event.key.toLowerCase() === 'k' &&
    (event.ctrlKey || event.metaKey) &&
    !event.altKey &&
    !event.shiftKey &&
    !event.defaultPrevented &&
    !dialogOpen()
  );
}
