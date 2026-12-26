/**
 * Copies `text` to the clipboard and says whether it worked.
 *
 * `navigator.clipboard` exists only in a secure context (HTTPS or localhost).
 * A contest served over plain HTTP on a lab network has none, so the copy falls
 * back to a selected off-screen textarea and `document.execCommand('copy')`,
 * which browsers still honour inside a click.
 */
export async function copyText(text: string): Promise<boolean> {
  if (typeof navigator !== 'undefined' && navigator.clipboard) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // A denied permission: try the fallback below.
    }
  }
  return copyWithSelection(text);
}

function copyWithSelection(text: string): boolean {
  if (typeof document === 'undefined') return false;
  const area = document.createElement('textarea');
  area.value = text;
  area.setAttribute('readonly', '');
  area.style.position = 'fixed';
  area.style.top = '-1000px';
  area.style.opacity = '0';
  const focused =
    document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null;
  // An open dialog takes focus back from anything outside it, and the copy
  // needs the selection: the textarea goes inside the dialog.
  (focused?.closest('[role="dialog"]') ?? document.body).appendChild(area);
  area.select();
  let copied = false;
  try {
    // The only copy a page outside a secure context can make.
    copied = document.execCommand('copy');
  } catch {
    copied = false;
  }
  area.remove();
  focused?.focus();
  return copied;
}
