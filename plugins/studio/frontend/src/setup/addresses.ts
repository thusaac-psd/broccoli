// The addresses a broadcast's screens open, built from a broadcast key.

/** Where a source of the program overlay opens, with its name for the list. */
export function overlayAddress(
  origin: string,
  contestId: number,
  key: string,
  { source, check = false }: { source: string; check?: boolean },
): string {
  const fragment = new URLSearchParams({ key, source });
  return `${origin}/screen/contests/${contestId}/program#${fragment.toString()}${
    check ? '&check' : ''
  }`;
}

/** The director console, for a tablet signed in as staff. */
export function consoleAddress(origin: string, contestId: number): string {
  return `${origin}/contests/${contestId}/studio`;
}

/** The overlay sources a production desk runs: the main OBS and its spare. */
export const OVERLAY_SOURCES = [
  'program@obs-main',
  'program@obs-backup',
] as const;

/**
 * Whether a key is one a director console made for itself, by the label it
 * gives it: those are listed apart, never offered for OBS.
 */
export function isConsoleKey(label: string, consolePrefix: string): boolean {
  return label.startsWith(consolePrefix);
}
