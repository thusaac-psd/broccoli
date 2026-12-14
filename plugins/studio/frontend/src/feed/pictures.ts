// Team pictures for a screen: every logo and photo the board names, fetched
// once with the broadcast key (an image address cannot carry it) and drawn
// from object URLs, so a scene that shows one fetches nothing.

/** How many pictures load at once: a roster's worth without a flood. */
export const PICTURES_AT_ONCE = 4;

export interface PictureDeps {
  /** The picture `hash`'s bytes; rejects when they cannot be read. */
  load: (hash: string) => Promise<Blob>;
  toUrl: (blob: Blob) => string;
  revoke: (url: string) => void;
  /** Called when a picture arrives. */
  onChange: () => void;
}

/**
 * The pictures a screen has loaded, by content hash. A hash names its bytes
 * for good, so a loaded picture is kept until the screen closes and a
 * failed one keeps whatever it had (nothing) until the next `want` asks
 * again.
 */
export class PictureCache {
  readonly #deps: PictureDeps;
  readonly #urls = new Map<string, string>();
  readonly #queued: string[] = [];
  readonly #busy = new Set<string>();
  #running = 0;
  #closed = false;

  constructor(deps: PictureDeps) {
    this.#deps = deps;
  }

  /** The object URL of `hash`, once it has loaded. */
  url(hash: string | null | undefined): string | null {
    return (hash && this.#urls.get(hash)) || null;
  }

  /** Loads every one of `hashes` not loaded or loading yet. */
  want(hashes: Iterable<string>) {
    for (const hash of hashes) {
      if (this.#urls.has(hash) || this.#busy.has(hash)) continue;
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
            this.#deps.onChange();
          },
          () => {},
        )
        .finally(() => {
          this.#busy.delete(hash);
          this.#running -= 1;
          this.#pump();
        });
    }
  }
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
