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

/**
 * Whether `origin` names this machine only (localhost, 127.0.0.0/8, ::1):
 * addresses built from it work on no OBS machine or tablet but this one.
 */
export function isLoopback(origin: string): boolean {
  const host = new URL(origin).hostname;
  return (
    host === 'localhost' ||
    host.endsWith('.localhost') ||
    host === '[::1]' ||
    /^127\.\d+\.\d+\.\d+$/.test(host)
  );
}

/** The MC's companion page, for a tablet that opens with a desk key alone. */
export function mcAddress(
  origin: string,
  contestId: number,
  key: string,
): string {
  const fragment = new URLSearchParams({ key });
  return `${origin}/screen/contests/${contestId}/mc#${fragment.toString()}`;
}

/**
 * The dock OBS shows beside its scenes, with the overlays' key. Each OBS
 * has its own `source`: a dock judges its own reach by it, and says whether
 * its OBS is streaming under it.
 */
export function dockAddress(
  origin: string,
  contestId: number,
  key: string,
  source: string,
): string {
  const fragment = new URLSearchParams({ key, source });
  return `${origin}/screen/contests/${contestId}/dock#${fragment.toString()}`;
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

/** The docks of the same OBS machines, in the same order. */
export const DOCK_SOURCES = ['dock@obs-main', 'dock@obs-backup'] as const;

/**
 * The check card's own source name: never an overlay's, so a live check card
 * never hides a dead program overlay in the studio's list.
 */
export const CHECK_SOURCE = 'check@obs-main';

/** The file the relay machine keeps contest `contestId`'s relay key in. */
export function relayKeyFile(contestId: number): string {
  return `relay-c${contestId}.key`;
}

/**
 * The command that saves a relay key where only its owner reads it. The key
 * goes in a file, not on the relay's command line, which the process list
 * shows to every user of the machine.
 */
export function relayKeyCommand(contestId: number, key: string): string {
  return `(umask 077; printf '%s\\n' '${key}' > ${relayKeyFile(contestId)})`;
}

/** The command that starts the relay, from the bundle's `tools/studio`. */
export function relayCommand(origin: string, contestId: number): string {
  return `./broccoli-feeds relay --server ${origin} --contest ${contestId} --key-file ${relayKeyFile(contestId)}`;
}
