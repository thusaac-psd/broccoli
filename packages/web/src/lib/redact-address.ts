// What a page reports about itself never carries its address's fragment. A
// screen page reads its key from there (`#key=`, see `@broccoli/web-sdk/screen`),
// and the browser keeps the fragment off the wire for that reason: a report
// must not be what sends it.

/** `url` without its fragment. */
export function withoutFragment(url: string): string {
  const at = url.indexOf('#');
  return at === -1 ? url : url.slice(0, at);
}

/**
 * `text` (an error's message or stack) without `fragment` (`location.hash`,
 * `#` included) wherever it appears, whole or with its `#` dropped.
 */
export function withoutAddressFragment(text: string, fragment: string): string {
  const bare = fragment.startsWith('#') ? fragment.slice(1) : fragment;
  if (bare === '') return text;
  return text.split(`#${bare}`).join('').split(bare).join('');
}
