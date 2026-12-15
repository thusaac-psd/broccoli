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
  health: 'live' | 'behind' | 'degraded' | 'silent';
}

/** How long a source must stay silent, across this dock's own reads,
    before it is reloaded. */
export const SILENT_FOR_MS = 20_000;
/** The fewest reads in a row that must find it silent. */
export const SILENT_READS = 3;
/** How long after a failed read, or one that found this dock itself not
    live, no silence counts: the server or the network was away, and the
    overlays held their frame on purpose. */
export const QUIET_AFTER_TROUBLE_MS = 15_000;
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

interface Silence {
  /** When this dock first read it silent, in this run of reads. */
  since: number;
  reads: number;
}

export interface Reload {
  source: string;
  inputName: string;
  /** How long this dock has read it silent, in seconds. */
  silentSecs: number;
}

/**
 * Picks the silent sources to reload, only on evidence that the page
 * itself died: silent in `SILENT_READS` reads in a row spanning
 * `SILENT_FOR_MS`, each answered while this dock itself read live, with no
 * trouble in that span or `QUIET_AFTER_TROUBLE_MS` before it. A server or
 * network that was away leaves every overlay silent at once, holding its
 * frame; reloading them then would blank the air.
 */
export class Reloader {
  private readonly self: string;
  private readonly tries = new Map<string, Tries>();
  private readonly silence = new Map<string, Silence>();
  private troubleAt = Number.NEGATIVE_INFINITY;

  /** `self` is this dock's own source name. */
  constructor(self: string) {
    this.self = self;
  }

  /** A read that failed: no silence counts for a while. */
  failed(now: number): void {
    this.troubleAt = now;
    this.silence.clear();
  }

  /** What one answered read says is due for a reload. */
  due(
    health: readonly SourceHealth[],
    inObs: ReadonlyMap<string, string>,
    now: number,
  ): Reload[] {
    if (health.find((s) => s.source === this.self)?.health !== 'live') {
      this.failed(now);
      return [];
    }
    const quiet = now - this.troubleAt >= QUIET_AFTER_TROUBLE_MS;
    const due: Reload[] = [];
    for (const source of health) {
      if (source.health !== 'silent') {
        this.silence.delete(source.source);
        this.tries.delete(source.source);
        continue;
      }
      if (!quiet) continue;
      const silence = this.silence.get(source.source) ?? {
        since: now,
        reads: 0,
      };
      silence.reads += 1;
      this.silence.set(source.source, silence);
      const inputName = inObs.get(source.source);
      if (
        !inputName ||
        silence.reads < SILENT_READS ||
        now - silence.since < SILENT_FOR_MS
      )
        continue;
      const tries = this.tries.get(source.source) ?? { count: 0, nextAt: 0 };
      if (now < tries.nextAt) continue;
      tries.count += 1;
      tries.nextAt =
        now + Math.min(FIRST_WAIT_MS * 2 ** (tries.count - 1), MOST_WAIT_MS);
      this.tries.set(source.source, tries);
      due.push({
        source: source.source,
        inputName,
        silentSecs: Math.round((now - silence.since) / 1000),
      });
    }
    return due;
  }
}
