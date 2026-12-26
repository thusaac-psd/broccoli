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
 * The check cards of the same OBS machines: never an overlay's name, so a
 * live check card never hides a dead program overlay in the studio's list.
 */
export const CHECK_SOURCES = ['check@obs-main', 'check@obs-backup'] as const;

/** The commands that set up the danmaku agent on the streaming machine:
    its secrets first, asked for on the terminal, then the service. */
export function danmakuCommands(
  origin: string,
  contestId: number,
): { init: string; install: string; uninstall: string } {
  return {
    init: `sudo ./broccoli-feeds danmaku init --contest ${contestId}`,
    install: `sudo ./broccoli-feeds danmaku install --server ${origin} --contest ${contestId}`,
    uninstall: `sudo ./broccoli-feeds danmaku uninstall --contest ${contestId}`,
  };
}

/**
 * The command that installs contest `contestId`'s relay as a service on
 * the relay machine, from the bundle's `tools/studio`. It asks for the key
 * without echoing it, so the key stays off the command line and out of the
 * shell's history.
 */
export function relayInstallCommand(origin: string, contestId: number): string {
  return `sudo ./broccoli-feeds relay install --server ${origin} --contest ${contestId}`;
}

/**
 * The command that installs the capture agent on a Linux contestant machine:
 * the script and the agent both come from this server, and the agent asks
 * for the enrolment code on the terminal, so the code is never typed into
 * the command or saved.
 */
export function captureInstallCommand(origin: string): string {
  return `curl -fsSL ${origin}/assets/studio/capture-install.sh | sudo sh -s -- ${origin}`;
}

/** The command that removes everything the capture agent's install left. */
export const CAPTURE_UNINSTALL_COMMAND =
  'sudo /usr/local/lib/broccoli-capture/broccoli-feeds capture uninstall';

/** Where this server lists the capture agent's downloads and digests. */
export const CAPTURE_MANIFEST_PATH = '/downloads/feeds/manifest.json';

/** The command that stops and removes contest `contestId`'s relay service. */
export function relayUninstallCommand(contestId: number): string {
  return `sudo ./broccoli-feeds relay uninstall --contest ${contestId}`;
}

/**
 * The command that installs contest `contestId`'s director, which suggests
 * what goes on air: on the relay machine the relay runs it, anywhere else
 * it runs as its own service. It asks for the key without echoing it.
 */
export function directorInstallCommand(
  origin: string,
  contestId: number,
): string {
  return `sudo ./broccoli-feeds director install --server ${origin} --contest ${contestId}`;
}

/** The command that stops contest `contestId`'s director and removes its key. */
export function directorUninstallCommand(contestId: number): string {
  return `sudo ./broccoli-feeds director uninstall --contest ${contestId}`;
}
