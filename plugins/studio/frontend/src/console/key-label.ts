// The label a director console gives the broadcast key it makes for itself.
// It is a marker, not text for people: the same in every language, so any
// browser tells a console's key from one for OBS. Pages show it translated.

const PREFIX = 'studio-console:';

/** The label of the key a console opened by `username` makes. */
export function consoleKeyLabel(username: string): string {
  return `${PREFIX}${username}`;
}

/** Whose console a key belongs to, or null for a key made for OBS. */
export function consoleKeyOwner(label: string): string | null {
  return label.startsWith(PREFIX) ? label.slice(PREFIX.length) : null;
}
