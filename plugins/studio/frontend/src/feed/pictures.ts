// Team pictures for a screen: every logo and photo the board names, fetched
// once with the broadcast key (an image address cannot carry it) and drawn
// from object URLs, so a scene that shows one fetches nothing.

/** How many pictures load at once: a roster's worth without a flood. */
export const PICTURES_AT_ONCE = 4;
/** How long a picture that failed waits before it is asked for again,
    twice as long after each failure up to `PICTURE_RETRY_MAX_MS`: a
    picture store that is down is not asked for every picture at every
    board read, on every screen. */
export const PICTURE_RETRY_MS = 4_000;
export const PICTURE_RETRY_MAX_MS = 64_000;

export interface PictureDeps {
  /** The picture `hash`'s bytes; rejects when they cannot be read. */
  load: (hash: string) => Promise<Blob>;
  toUrl: (blob: Blob) => string;
  revoke: (url: string) => void;
  /** Called when a picture arrives, or what `failing` tells changes. */
  onChange: () => void;
  /** The time in ms, for how long a failed picture waits. */
  now: () => number;
}

/** A picture whose last load failed: how, how often, and until when it
    waits. */
interface Failed {
  status: string;
  times: number;
  until: number;
}

/**
 * The pictures a screen has loaded, by content hash. A hash names its bytes
 * for good, so a loaded picture is kept until the screen closes. A failed
 * one keeps whatever it had (nothing) and is asked for again by a `want`
 * once its wait is over.
 */
export class PictureCache {
  readonly #deps: PictureDeps;
  readonly #urls = new Map<string, string>();
  readonly #queued: string[] = [];
  readonly #busy = new Set<string>();
  readonly #failed = new Map<string, Failed>();
  #running = 0;
  #closed = false;

  constructor(deps: PictureDeps) {
    this.#deps = deps;
  }

  /** The object URL of `hash`, once it has loaded. */
  url(hash: string | null | undefined): string | null {
    return (hash && this.#urls.get(hash)) || null;
  }

  /**
   * The pictures that fail now, by count and status, or null while none
   * does: `3 team pictures fail: 503 ×2 · unreached ×1`.
   */
  failing(): string | null {
    if (this.#failed.size === 0) return null;
    const by = new Map<string, number>();
    for (const { status } of this.#failed.values()) {
      by.set(status, (by.get(status) ?? 0) + 1);
    }
    const how = [...by]
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([status, count]) => `${status} ×${count}`)
      .join(' · ');
    const count = this.#failed.size;
    return `${count} team picture${count === 1 ? '' : 's'} fail${count === 1 ? 's' : ''}: ${how}`;
  }

  /**
   * Loads every one of `hashes` not loaded or loading yet, and not waiting
   * after a failure. With `every`, they are every picture wanted now: one
   * that failed and is not among them (a team's picture replaced or taken
   * away) is forgotten, so `failing` tells only of pictures still wanted.
   */
  want(hashes: Iterable<string>, { every = false } = {}) {
    const now = this.#deps.now();
    const named = new Set(hashes);
    if (every) {
      const told = this.failing();
      for (const hash of [...this.#failed.keys()]) {
        if (!named.has(hash)) this.#failed.delete(hash);
      }
      if (this.failing() !== told) this.#deps.onChange();
    }
    for (const hash of named) {
      if (this.#urls.has(hash) || this.#busy.has(hash)) continue;
      if ((this.#failed.get(hash)?.until ?? -Infinity) > now) continue;
      this.#busy.add(hash);
      this.#queued.push(hash);
    }
    this.#pump();
  }

  /** Revokes every URL; later arrivals are dropped. */
  close() {
    this.#closed = true;
    for (const url of this.#urls.values()) this.#deps.revoke(url);
    this.#urls.clear();
    this.#queued.length = 0;
  }

  #pump() {
    while (!this.#closed && this.#running < PICTURES_AT_ONCE) {
      const hash = this.#queued.shift();
      if (hash === undefined) return;
      this.#running += 1;
      void this.#deps
        .load(hash)
        .then(
          (blob) => {
            if (this.#closed) return;
            this.#urls.set(hash, this.#deps.toUrl(blob));
            this.#failed.delete(hash);
            this.#deps.onChange();
          },
          (error: unknown) => {
            if (this.#closed) return;
            const told = this.failing();
            const times = (this.#failed.get(hash)?.times ?? 0) + 1;
            this.#failed.set(hash, {
              status: statusOf(error),
              times,
              until:
                this.#deps.now() +
                Math.min(
                  PICTURE_RETRY_MAX_MS,
                  PICTURE_RETRY_MS * 2 ** (times - 1),
                ),
            });
            if (this.failing() !== told) this.#deps.onChange();
          },
        )
        .finally(() => {
          this.#busy.delete(hash);
          this.#running -= 1;
          this.#pump();
        });
    }
  }
}

/** How a load failed: the status the server answered, or `unreached`. */
function statusOf(error: unknown): string {
  const status =
    typeof error === 'object' && error !== null && 'status' in error
      ? (error as { status: unknown }).status
      : undefined;
  return typeof status === 'number' ? String(status) : 'unreached';
}

/**
 * The pictures `rows` name, each once: every logo before any photo, since
 * logos are small and more scenes draw them.
 */
export function pictureHashes(
  rows: { logo_hash?: string; photo_hash?: string }[],
): Set<string> {
  const hashes = new Set<string>();
  for (const row of rows) if (row.logo_hash) hashes.add(row.logo_hash);
  for (const row of rows) if (row.photo_hash) hashes.add(row.photo_hash);
  return hashes;
}
