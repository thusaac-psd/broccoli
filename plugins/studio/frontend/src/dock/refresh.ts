// The dock reloads an overlay that went silent in OBS: a page that stopped
// reporting has stopped drawing too, and a fresh load is what brings it
// back. It never reloads a page that reports, so nothing on air flickers.

/** A browser source in OBS, with the address it loads. */
export interface BrowserInput {
  inputName: string;
  url: string;
}

/** How one source stands, as the server reads it with the key. */
export interface SourceHealth {
  source: string;
  health: 'live' | 'behind' | 'silent';
  /** Epoch milliseconds. */
  lastSeenAt: number;
}

/** How long a source must be silent before it is reloaded. */
export const SILENT_FOR_MS = 20_000;
/** The wait before the same source is reloaded again; it doubles with each
    reload while it stays silent, up to `MOST_WAIT_MS`. */
export const FIRST_WAIT_MS = 30_000;
export const MOST_WAIT_MS = 5 * 60_000;

/**
 * The source name each browser source of contest `contestId` reports as,
 * by its address: `#source=`, else what its page calls itself.
 */
export function sourcesInObs(
  inputs: readonly BrowserInput[],
  contestId: number,
): Map<string, string> {
  const found = new Map<string, string>();
  for (const input of inputs) {
    let url: URL;
    try {
      url = new URL(input.url);
    } catch {
      continue;
    }
    const page = new RegExp(
      `^/screen/contests/${contestId}/(program|mc)$`,
    ).exec(url.pathname)?.[1];
    if (!page) continue;
    const params = new URLSearchParams(url.hash.slice(1));
    const named = params.get('source')?.trim();
    const source =
      named ||
      (page === 'mc' ? 'mc' : params.has('check') ? 'check' : 'program');
    found.set(source, input.inputName);
  }
  return found;
}

interface Tries {
  count: number;
  nextAt: number;
}

export interface Reload {
  source: string;
  inputName: string;
  /** How long it had been silent, in seconds. */
  silentSecs: number;
}

/** Picks the silent sources to reload, each with a growing wait. */
export class Reloader {
  private readonly tries = new Map<string, Tries>();

  due(
    health: readonly SourceHealth[],
    inObs: ReadonlyMap<string, string>,
    now: number,
  ): Reload[] {
    const due: Reload[] = [];
    for (const source of health) {
      if (source.health !== 'silent') {
        this.tries.delete(source.source);
        continue;
      }
      const inputName = inObs.get(source.source);
      const silentFor = now - source.lastSeenAt;
      if (!inputName || silentFor < SILENT_FOR_MS) continue;
      const tries = this.tries.get(source.source) ?? { count: 0, nextAt: 0 };
      if (now < tries.nextAt) continue;
      tries.count += 1;
      tries.nextAt =
        now + Math.min(FIRST_WAIT_MS * 2 ** (tries.count - 1), MOST_WAIT_MS);
      this.tries.set(source.source, tries);
      due.push({
        source: source.source,
        inputName,
        silentSecs: Math.round(silentFor / 1000),
      });
    }
    return due;
  }
}
