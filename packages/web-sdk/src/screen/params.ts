// A screen page (a plugin page with `frame = "none"`, under `/screen/`) is
// opened by streaming software or a venue display, not by a signed-in
// person. What it needs to run comes in the address's fragment, which the
// browser never sends to a server and so never lands in a log:
// `/screen/...#key=...&lang=zh-CN`.

/** Where screen pages live: the host draws no app around them. */
export const SCREEN_PATH_PREFIX = '/screen/';

/** Whether `pathname` is a screen page's. */
export function isScreenPath(pathname: string): boolean {
  return pathname.startsWith(SCREEN_PATH_PREFIX);
}

/** The parameters in a screen page's fragment (`#a=1&b=2`). */
export function screenParams(
  hash: string = typeof location === 'undefined' ? '' : location.hash,
): URLSearchParams {
  return new URLSearchParams(hash.startsWith('#') ? hash.slice(1) : hash);
}

/**
 * The key the screen reads with (`#key=`), sent as the header the route
 * asks for, or null when the address carries none.
 */
export function screenKey(
  params: URLSearchParams = screenParams(),
): string | null {
  const key = params.get('key')?.trim();
  return key ? key : null;
}

/**
 * The language the screen speaks (`#lang=`), whatever the browser prefers:
 * streaming software usually runs in English while the broadcast does not.
 */
export function screenLocale(
  params: URLSearchParams = screenParams(),
): string | null {
  const lang = params.get('lang')?.trim();
  return lang ? lang : null;
}
