// Which key presses are the console's own. Its hotkeys listen on the whole
// window, so a control that reads keys itself has to keep them.

/** Where keys pick, type ahead or close: an open menu, a list, a dialog. */
const LAYERS = ['listbox', 'menu', 'dialog', 'alertdialog'];
/** What reads keys while it holds the focus. */
const OWNERS = [...LAYERS, 'combobox'].map((r) => `[role="${r}"]`).join(',');
/** A layer still open; one fading out reads no more keys. */
const OPEN = LAYERS.map((r) => `[role="${r}"]:not([data-state="closed"])`).join(
  ',',
);

/**
 * Whether `event` belongs to something else than the console: a control
 * acted on it, an input method is composing with it, or a menu, a picker or
 * a dialog is open or holds the focus.
 */
export function keyTaken(event: KeyboardEvent): boolean {
  if (event.defaultPrevented || event.isComposing) return true;
  if (event.target instanceof Element && event.target.closest(OWNERS)) {
    return true;
  }
  return document.querySelector(OPEN) !== null;
}
