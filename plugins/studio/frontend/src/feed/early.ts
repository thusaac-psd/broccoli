// The feeds most likely to go on air next, played early: hidden and muted,
// so the cut to them starts on a full moving picture instead of waiting for
// a connection and its first keyframe. A cut takes over an early feed only
// while it plays; any other is closed and the cut connects as it would have
// without it, so an early feed that fails never delays one.

import type { NextFeeds } from './types.ts';
import { type FeedState, feedUrl, playWhep, shotFeeds } from './whep.ts';

/** An early feed that drew no frame for this long is not taken on air. */
export const EARLY_FRESH_MS = 1_000;

/** The addresses of the feeds the shot `next` plays, those `ShotFrame`
    plays of it (`shotFeeds`), while team screens may go on air or not. */
export function earlyUrls(
  relay: string | null,
  contestId: number,
  next: NextFeeds | null,
  screens: boolean,
): string[] {
  if (!relay || !next) return [];
  const { main, cam } = shotFeeds(next.scene, next.view, screens);
  return next.teams.flatMap((team) =>
    (cam ? ([main, 'cam'] as const) : [main]).map((kind) =>
      feedUrl(relay, contestId, team, kind),
    ),
  );
}

/** What the slot that takes a feed over hears of it (`playWhep`). */
export interface FeedHears {
  onState: (state: FeedState) => void;
  onLeave: () => void;
}

interface Early {
  video: HTMLVideoElement;
  stop: () => void;
  playing: boolean;
  /** When (performance.now) it last drew a frame. */
  drewAt: number | null;
  hears: FeedHears | null;
}

/** What the early feeds need of the page. */
export interface EarlyHost {
  /** A muted video, laid out where nobody sees it. */
  video: () => HTMLVideoElement;
  play: typeof playWhep;
  now: () => number;
}

/** A page's early feeds, by address. */
export class EarlyFeeds {
  private readonly feeds = new Map<string, Early>();
  private readonly host: EarlyHost;
  constructor(host: EarlyHost = page) {
    this.host = host;
  }

  /** Plays exactly `urls` early: closes every other, and connects each new
      one, showing the relay `token`. */
  want(urls: readonly string[], token?: () => Promise<string | null>) {
    for (const [url, early] of this.feeds) {
      if (!urls.includes(url)) this.end(url, early);
    }
    for (const url of urls) {
      if (!this.feeds.has(url)) this.feeds.set(url, this.begin(url, token));
    }
  }

  /** Whether the feed at `url` plays now, so a cut may take it over. */
  ready(url: string): boolean {
    const early = this.feeds.get(url);
    return (
      !!early?.playing &&
      early.drewAt !== null &&
      this.host.now() - early.drewAt < EARLY_FRESH_MS
    );
  }

  /** Hands over the feed at `url` if it is `ready`: its video, to put on
      air as it is, and what stops it. `hears` is told of it from now on. */
  take(
    url: string,
    hears: FeedHears,
  ): { video: HTMLVideoElement; stop: () => void } | null {
    const early = this.feeds.get(url);
    if (!early || !this.ready(url)) return null;
    this.feeds.delete(url);
    early.hears = hears;
    return { video: early.video, stop: early.stop };
  }

  close() {
    this.want([]);
  }

  private begin(url: string, token?: () => Promise<string | null>): Early {
    const video = this.host.video();
    const early: Early = {
      video,
      stop: () => {},
      playing: false,
      drewAt: null,
      hears: null,
    };
    const drew = () => {
      // On air its slot hears of it: nobody asks when it last drew.
      if (early.hears) return;
      early.drewAt = this.host.now();
      video.requestVideoFrameCallback(drew);
    };
    video.requestVideoFrameCallback(drew);
    early.stop = this.host.play(
      url,
      video,
      (state) => {
        early.playing = state === 'playing';
        early.hears?.onState(state);
      },
      token,
      true,
      () => early.hears?.onLeave(),
    );
    return early;
  }

  private end(url: string, early: Early) {
    this.feeds.delete(url);
    early.stop();
    early.video.remove();
  }
}

/** A muted video for one feed. */
export function feedVideo(): HTMLVideoElement {
  const video = document.createElement('video');
  video.muted = true;
  video.autoplay = true;
  video.playsInline = true;
  return video;
}

const page: EarlyHost = {
  video: () => {
    const video = feedVideo();
    // Laid out, or the browser never starts it; seen by nobody.
    video.className = 'bc-early';
    document.body.append(video);
    return video;
  },
  play: playWhep,
  now: () => performance.now(),
};
