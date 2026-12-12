// Which errors the window's `error` and `unhandledrejection` listeners see
// are page crashes worth an operator's attention. Browsers raise some errors
// that never mean the page broke; reported as crashes, they bury the real
// ones on the operations view in the middle of a contest.
//
// Each rule here is narrow on purpose. A real crash reported is cheap, a
// real crash hidden is not: when a rule is unsure, it lowers the error to a
// `minor` one (kept in the steps a user's own report attaches, and in the
// server's error log) rather than dropping it. Errors the error boundaries
// catch never come through here: those are always crashes.

/**
 * - `crash`: reported to operators as a page crash.
 * - `minor`: not raised as a crash, but kept as a step and logged.
 * - `ignore`: dropped; it never means anything went wrong.
 */
export type ErrorVerdict = 'crash' | 'minor' | 'ignore';

/**
 * ResizeObserver's notice that it skipped a frame of notifications to avoid
 * an infinite layout loop; the observers run again on the next frame. The
 * spec has the browser report it as an error with no error object. Chromium
 * says the first, older Chromium the second.
 */
const RESIZE_OBSERVER_MESSAGES = new Set([
  'ResizeObserver loop completed with undelivered notifications.',
  'ResizeObserver loop limit exceeded',
]);

/** Schemes of code a browser extension injected into the page. Safari
 * masks the URL of an extension's script as `webkit-masked-url://hidden/`. */
const EXTENSION_URL =
  /^(?:chrome-extension|moz-extension|safari-extension|safari-web-extension|ms-browser-extension|webkit-masked-url):\/\//;

/** The URL of the first frame of a stack, in V8's (`at f (url:1:2)`,
 * `at url:1:2`) or Firefox's and Safari's (`f@url:1:2`) format. */
function topFrameUrl(stack: string | undefined): string | undefined {
  if (!stack) return undefined;
  for (const line of stack.split('\n')) {
    const v8 = /^\s*at (?:.*? \()?(\S+?)(?::\d+){0,2}\)?\s*$/.exec(line);
    if (v8) return v8[1];
    const gecko = /^[^@\s]*@(\S+?)(?::\d+){0,2}\s*$/.exec(line);
    if (gecko) return gecko[1];
  }
  return undefined;
}

/** Whether the error was thrown by a browser extension's code: the script
 * it came from, or the innermost frame of its stack, is an extension's. */
function fromExtension(
  filename: string | undefined,
  stack: string | undefined,
) {
  if (filename && EXTENSION_URL.test(filename)) return true;
  const top = topFrameUrl(stack);
  return top !== undefined && EXTENSION_URL.test(top);
}

/** What the window's `error` event carried. */
export interface WindowError {
  message: string;
  filename?: string;
  lineno?: number;
  error?: unknown;
}

/** An error from the window's `error` event. */
export function classifyWindowError(event: WindowError): ErrorVerdict {
  const stack = event.error instanceof Error ? event.error.stack : undefined;
  if (event.error == null && RESIZE_OBSERVER_MESSAGES.has(event.message)) {
    return 'ignore';
  }
  // A script from another origin threw: the browser hides everything about
  // it. The app's own scripts are same-origin, so this is most likely an
  // extension or another page's script, but it cannot be told apart from a
  // crash in a cross-origin plugin: lowered, not dropped.
  if (
    event.error == null &&
    (event.message === 'Script error.' || event.message === 'Script error') &&
    !event.filename &&
    !event.lineno
  ) {
    return 'minor';
  }
  if (fromExtension(event.filename, stack)) return 'minor';
  return 'crash';
}

/** A promise rejection nothing handled. */
export function classifyRejection(reason: unknown): ErrorVerdict {
  // A request the app cancelled itself (the user left the page, a newer
  // request replaced it) rejects with an `AbortError` that only says so. A
  // timeout rejects with a `TimeoutError` instead, which stays a crash.
  if (
    typeof reason === 'object' &&
    reason !== null &&
    (reason as { name?: unknown }).name === 'AbortError'
  ) {
    return 'minor';
  }
  if (reason instanceof Error && fromExtension(undefined, reason.stack)) {
    return 'minor';
  }
  return 'crash';
}
