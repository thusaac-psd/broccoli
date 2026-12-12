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

/**
 * The elements that are entirely out of the window, drawn as empty boxes of
 * their own size. Their contents cannot show, and leaving them out keeps the
 * copy of a long page (a statement scrolled far down, a long list) small:
 * drawing the copy is the one step that cannot be split up.
 *
 * Only a block keeps its size once emptied (its width and height are copied
 * in pixels), and one whose contents spill out of it into the window is
 * kept whole, so that nothing that would show is lost.
 */
function offscreenBlocks(): { blocks: Set<Element>; kept: number } {
  const blocks = new Set<Element>();
  let kept = 0;
  const width = window.innerWidth;
  const height = window.innerHeight;
  const walker = document.createTreeWalker(
    document.body,
    NodeFilter.SHOW_ELEMENT,
    (node) => {
      const el = node as Element;
      kept++;
      if (!(el instanceof HTMLElement)) return NodeFilter.FILTER_SKIP;
      const rect = el.getBoundingClientRect();
      // Contents that spill out of the box reach right and down from it.
      const spillX = Math.max(0, el.scrollWidth - el.clientWidth);
      const spillY = Math.max(0, el.scrollHeight - el.clientHeight);
      const out =
        rect.top > height ||
        rect.left > width ||
        rect.bottom + spillY < 0 ||
        rect.right + spillX < 0;
      if (!out) return NodeFilter.FILTER_SKIP;
      const { display } = getComputedStyle(el);
      if (display === 'none' || display === 'contents') {
        return NodeFilter.FILTER_SKIP;
      }
      if (display.startsWith('inline')) return NodeFilter.FILTER_SKIP;
      blocks.add(el);
      return NodeFilter.FILTER_REJECT;
    },
  );
  while (walker.nextNode());
  return { blocks, kept };
}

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

/** The longest the picture holds the main thread at a time, in ms: short
 * enough that typing, scrolling and animations go on while it is taken. */
const SLICE_MS = 12;

/** Lets the browser handle input and paint before going on. */
function yieldToPage(): Promise<void> {
  const scheduler = (
    globalThis as { scheduler?: { yield?: () => Promise<void> } }
  ).scheduler;
  if (scheduler?.yield) return scheduler.yield();
  // A message runs after pending input and paint, without the 4 ms
  // clamp that nested timeouts get.
  return new Promise((resolve) => {
    const channel = new MessageChannel();
    channel.port1.onmessage = () => resolve();
    channel.port2.postMessage(null);
  });
}

export interface CaptureOptions {
  /** How far along the picture is, from 0 to 1. */
  onProgress?: (fraction: number) => void;
  /** Stops the picture, which then rejects with the signal's reason. */
  signal?: AbortSignal;
}

/** A JPEG of the visible page, or null when the browser cannot draw it or
 * it stays too large to send.
 *
 * Copying the page is done a few milliseconds at a time, handing the main
 * thread back to the page in between, so the page and the report dialog
 * stay responsive however large the page is. */
export async function capturePage({
  onProgress,
  signal,
}: CaptureOptions = {}): Promise<Blob | null> {
  const { domToCanvas } = await import('modern-screenshot');
  signal?.throwIfAborted();
  const width = window.innerWidth;
  const height = window.innerHeight;
  // Copying the elements is most of the work; drawing and encoding the
  // copy is the rest, shown as the last tenth.
  const { blocks: emptied, kept } = offscreenBlocks();
  const total = Math.max(1, kept);
  let copied = 0;
  let sliceStart = performance.now();
  onProgress?.(0);
  const canvas = await domToCanvas(document.body, {
    width,
    height,
    scale: Math.min(window.devicePixelRatio || 1, MAX_WIDTH / width),
    filter: (node) =>
      included(node) &&
      !(node.parentElement && emptied.has(node.parentElement)),
    backgroundColor: getComputedStyle(document.body).backgroundColor,
    timeout: 5000,
    includeStyleProperties: standardProperties(),
    // The window's scroll: the body is drawn from its top, at its full
    // size (the picture's own edges crop it), so that what is scrolled
    // into view is not cut off with the rest.
    style: {
      marginTop: `${-window.scrollY}px`,
      marginLeft: `${-window.scrollX}px`,
      width: `${Math.max(width, document.body.scrollWidth)}px`,
      height: `${Math.max(height, document.body.scrollHeight)}px`,
      overflow: 'visible',
    },
    // Called, and awaited, once for each element copied.
    onCloneEachNode: async (node) => {
      if (node.nodeType !== Node.ELEMENT_NODE) return;
      copied++;
      if (performance.now() - sliceStart < SLICE_MS) return;
      onProgress?.(Math.min(0.9, (0.9 * copied) / total));
      await yieldToPage();
      signal?.throwIfAborted();
      sliceStart = performance.now();
    },
  });
  onProgress?.(0.9);
  for (const quality of [0.8, 0.6, 0.4]) {
    await yieldToPage();
    signal?.throwIfAborted();
    const blob = await toBlob(canvas, quality);
    if (blob && blob.size <= SCREENSHOT_MAX_BYTES) {
      onProgress?.(1);
      return blob;
    }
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
