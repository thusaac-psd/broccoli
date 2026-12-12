// A picture of the page as the user sees it, for a report: the visible part
// of the window, drawn from the page itself in the browser (nothing leaves
// it until the user sends the report). Dialogs, menus, popovers and toasts
// are left out, so the report dialog over the page is not in it. Anything
// under `data-private` is left out too.

/** The largest picture a report attaches; the server takes up to 1 MiB. */
export const SCREENSHOT_MAX_BYTES = 900 * 1024;
/** The widest picture, in pixels: wide enough to read, small enough to send. */
const MAX_WIDTH = 1600;

/** What floats over the page: never part of its picture. */
const OVERLAYS = [
  '[role="dialog"]',
  '[role="alertdialog"]',
  '[role="menu"]',
  '[role="listbox"]',
  '[role="tooltip"]',
  '[data-radix-popper-content-wrapper]',
  '[data-sonner-toaster]',
  '[data-private]',
].join(',');

function included(node: Node): boolean {
  if (!(node instanceof Element)) return true;
  if (node.matches(OVERLAYS)) return false;
  // A modal's backdrop: a fixed layer portalled straight into the body.
  if (
    node.parentElement === document.body &&
    node.hasAttribute('data-state') &&
    getComputedStyle(node).position === 'fixed'
  ) {
    return false;
  }
  return true;
}

/**
 * The CSS properties a picture copies onto each element: every standard one,
 * none of the custom ones (`--*`). A custom property is only an input to
 * the standard ones, and each element's computed style already holds what
 * it resolved to. Copying them is what made a picture slow: the code editor
 * defines nearly two thousand `--vscode-*` properties on the page's root,
 * every element inherits all of them, and the library copies each onto
 * every element it draws (a million style writes, seconds of a frozen page).
 */
function standardProperties(): string[] {
  const style = getComputedStyle(document.documentElement);
  const names: string[] = [];
  for (let i = 0; i < style.length; i++) {
    const name = style.item(i);
    if (!name.startsWith('--')) names.push(name);
  }
  return names;
}

function toBlob(canvas: HTMLCanvasElement, quality: number) {
  return new Promise<Blob | null>((resolve) =>
    canvas.toBlob(resolve, 'image/jpeg', quality),
  );
}

/** A JPEG of the visible page, or null when the browser cannot draw it or
 * it stays too large to send. */
export async function capturePage(): Promise<Blob | null> {
  const { domToCanvas } = await import('modern-screenshot');
  const width = window.innerWidth;
  const height = window.innerHeight;
  const canvas = await domToCanvas(document.body, {
    width,
    height,
    scale: Math.min(window.devicePixelRatio || 1, MAX_WIDTH / width),
    filter: included,
    backgroundColor: getComputedStyle(document.body).backgroundColor,
    timeout: 5000,
    includeStyleProperties: standardProperties(),
    // The window's scroll: the body is drawn from its top.
    style: {
      marginTop: `${-window.scrollY}px`,
      marginLeft: `${-window.scrollX}px`,
      overflow: 'hidden',
    },
  });
  for (const quality of [0.8, 0.6, 0.4]) {
    const blob = await toBlob(canvas, quality);
    if (blob && blob.size <= SCREENSHOT_MAX_BYTES) return blob;
  }
  return null;
}

/** `blob` in base64, as the report sends it. */
export async function toBase64(blob: Blob): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(binary);
}
