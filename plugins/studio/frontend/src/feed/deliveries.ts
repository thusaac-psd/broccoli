// The contest's delivery feeds (feeds of kind `deliveries`, which the host's
// feed lookup lists by the plugin that serves each), read for the floor maps
// that draw one, and only while one does.

import { pluginName } from '@broccoli/web-sdk/i18n';

import {
  type Delivery,
  type DeliveryList,
  readDeliveries,
} from '../slate/floor.ts';

/** One feed the contest's feed lookup lists. */
export interface DeliveryFeed {
  plugin_id: string;
  /** The route that serves it, under the plugin proxy. */
  path: string;
  /** The key, in the serving plugin's translations, of the feed's name. */
  label: string;
}

/** What a floor map reads deliveries through. */
export interface DeliveryReader {
  /** The contest's delivery feeds; null until looked up. */
  feeds: DeliveryFeed[] | null;
  /** What `plugin`'s feed lists now; null while it is unread, absent or
      refuses the reader. */
  of: (plugin: string) => Delivery[] | null;
  /** Reads `plugin`'s feed until the returned call, which a drawn map
      makes when it goes. */
  want: (plugin: string) => () => void;
}

/** How often a wanted feed is read, and the longest wait a run of failed
    reads backs off to. A read whose version is still current costs a few
    bytes. */
export const DELIVERY_MS = { read: 5_000, most: 60_000 };
/** How often the lookup is asked again while anything reads it. */
export const LOOKUP_MS = 60_000;

/** A read that answered with a status other than 2xx. */
class Refused {
  readonly status: number;
  constructor(status: number) {
    this.status = status;
  }
}

/**
 * The reads behind a [`DeliveryReader`]. Each wanted plugin has one loop: it
 * reads the feed the lookup names for it, every [`DELIVERY_MS.read`],
 * doubling the wait after each failure. A refusal or a plugin the lookup no
 * longer lists clears what it showed; a read that reaches no server keeps
 * it, as the board keeps its last frame.
 */
export class DeliveryReads {
  private readonly lookupUrl: string;
  private readonly urlOf: (feed: DeliveryFeed) => string;
  private readonly fetch: (url: string) => Promise<Response>;
  private readonly sleep: (ms: number, signal: AbortSignal) => Promise<void>;
  private readonly onChange: () => void;
  private readonly wanted = new Map<string, number>();
  private readonly loops = new Map<string, AbortController>();
  private readonly lists = new Map<string, DeliveryList>();
  private feedList: DeliveryFeed[] | null = null;
  private lookedAt: Promise<void> | null = null;
  private readonly closed = new AbortController();

  constructor(options: {
    lookupUrl: string;
    urlOf: (feed: DeliveryFeed) => string;
    fetch: (url: string) => Promise<Response>;
    sleep: (ms: number, signal: AbortSignal) => Promise<void>;
    onChange: () => void;
    /** Keeps the lookup current with nothing wanted: the slate editor
        lists the feeds to choose from. */
    lookupAlways?: boolean;
  }) {
    this.lookupUrl = options.lookupUrl;
    this.urlOf = options.urlOf;
    this.fetch = options.fetch;
    this.sleep = options.sleep;
    this.onChange = options.onChange;
    if (options.lookupAlways) void this.lookupLoop();
  }

  get feeds(): DeliveryFeed[] | null {
    return this.feedList;
  }

  of(plugin: string): Delivery[] | null {
    return this.lists.get(plugin)?.deliveries ?? null;
  }

  want(plugin: string): () => void {
    if (plugin === '' || this.closed.signal.aborted) return () => {};
    this.wanted.set(plugin, (this.wanted.get(plugin) ?? 0) + 1);
    if (!this.loops.has(plugin)) {
      const stop = new AbortController();
      this.loops.set(plugin, stop);
      void this.readLoop(plugin, stop.signal);
    }
    let held = true;
    return () => {
      if (!held) return;
      held = false;
      const left = (this.wanted.get(plugin) ?? 1) - 1;
      if (left > 0) {
        this.wanted.set(plugin, left);
        return;
      }
      this.wanted.delete(plugin);
      this.loops.get(plugin)?.abort();
      this.loops.delete(plugin);
      if (this.lists.delete(plugin)) this.onChange();
    };
  }

  close(): void {
    this.closed.abort();
    for (const stop of this.loops.values()) stop.abort();
    this.loops.clear();
  }

  /** The lookup, read at most once at a time; a failed one keeps the list
      it had. */
  private lookup(): Promise<void> {
    this.lookedAt ??= (async () => {
      try {
        const response = await this.fetch(this.lookupUrl);
        if (!response.ok) throw new Refused(response.status);
        const body: unknown = await response.json();
        this.feedList = Array.isArray(body)
          ? body.flatMap((raw: unknown) => {
              const f = raw as Record<string, unknown> | null;
              return f &&
                typeof f.plugin_id === 'string' &&
                typeof f.path === 'string' &&
                typeof f.label === 'string'
                ? [{ plugin_id: f.plugin_id, path: f.path, label: f.label }]
                : [];
            })
          : [];
        this.onChange();
      } catch {
        // Asked again on the next turn.
      } finally {
        this.lookedAt = null;
      }
    })();
    return this.lookedAt;
  }

  private async lookupLoop(): Promise<void> {
    const signal = this.closed.signal;
    while (!signal.aborted) {
      await this.lookup();
      await this.sleep(LOOKUP_MS, signal);
    }
  }

  private async readLoop(plugin: string, signal: AbortSignal): Promise<void> {
    let wait = DELIVERY_MS.read;
    // The waits slept since the lookup was last asked: it is asked on the
    // first turn and once a minute after.
    let sinceLookup = Infinity;
    while (!signal.aborted && !this.closed.signal.aborted) {
      if (this.feedList === null || sinceLookup >= LOOKUP_MS) {
        await this.lookup();
        sinceLookup = 0;
      }
      if (signal.aborted) return;
      const feed = this.feedList?.find((f) => f.plugin_id === plugin);
      if (!feed) {
        this.clear(plugin);
      } else {
        try {
          // The version held: while it is current, the answer is the
          // version alone.
          const held = this.lists.get(plugin) ?? null;
          const url = this.urlOf(feed);
          const response = await this.fetch(
            held
              ? `${url}${url.includes('?') ? '&' : '?'}version=${encodeURIComponent(held.version)}`
              : url,
          );
          if (!response.ok) throw new Refused(response.status);
          const list = readDeliveries(await response.json(), held);
          if (signal.aborted) return;
          if (list === held) {
            // Nothing changed.
          } else if (list) {
            this.lists.set(plugin, list);
            this.onChange();
          } else {
            this.clear(plugin);
          }
          wait = DELIVERY_MS.read;
        } catch (error) {
          if (signal.aborted) return;
          if (error instanceof Refused) this.clear(plugin);
          wait = Math.min(wait * 2, DELIVERY_MS.most);
        }
      }
      sinceLookup += wait;
      await this.sleep(wait, signal);
    }
  }

  private clear(plugin: string): void {
    if (this.lists.delete(plugin)) this.onChange();
  }
}

/** What a feed is called: its own label in the serving plugin's
    translations, else that plugin's name. */
export function feedName(
  lookup: (key: string) => string | undefined,
  feed: DeliveryFeed,
): string {
  return lookup(feed.label) ?? pluginName(lookup, feed.plugin_id);
}
