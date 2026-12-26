import { useApiBasePath, useApiFetch } from '@broccoli/web-sdk/api';
import {
  contestChannel,
  LiveConnection,
  type LiveReason,
  type LiveState,
} from '@broccoli/web-sdk/live';
import { sleep } from '@broccoli/web-sdk/utils';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { contestClock } from '../clock.ts';
import { readFloor } from '../slate/floor.ts';
import { kitPictures, readKit } from '../slate/kit.ts';
import type { SlateSource } from '../slate/SlateScene.tsx';
import { hidesResults } from '../standing.ts';
import type { Served } from '../suggestions/suggestions.ts';
import { Coalescer } from './coalesce.ts';
import { type DeliveryReader, DeliveryReads } from './deliveries.ts';
import { FeedTokens, type IssuedToken } from './feed-token.ts';
import { PICTURE_RETRY_MS, PictureCache, pictureHashes } from './pictures.ts';
import { screensAllowed } from './screens.ts';
import { given, notUpdatingFor, READ_TIMEOUT_MS } from './stale.ts';
import type {
  ActivityFeed,
  BoardFeed,
  CeremonyFeed,
  Crib,
  FeedSettings,
  RunFeed,
  ScreenContest,
  Show,
} from './types.ts';

/** The server's word that a key is revoked, unknown or miscopied: it looked
    the key up and refused it for good. It answers so for nothing else: a
    server that is down, restarting or cannot reach its database answers
    another error or none. */
const KEY_REFUSED = 'BROADCAST_KEY_INVALID';

/** The header a broadcast key rides. */
const KEY_HEADER = 'X-Broadcast-Key';

/** How often each read runs while the live stream is down. */
export const POLL_MS = {
  show: 1_000,
  board: 2_000,
  runs: 2_000,
  contest: 15_000,
  crib: 15_000,
  suggestions: 2_000,
  ceremony: 2_000,
  // As often as the board: what it says of the contest's results decides
  // whether screens may play, and an answer gone stale takes them off.
  feeds: 2_000,
  kit: 15_000,
  floor: 60_000,
  activity: 10_000,
};
/** How often each read runs anyway while the stream is up. */
const LIVE_POLL_MS = 15_000;
/** How often a ceremony the contest's plugin answered it does not serve is
    asked for again: the plugin may be updated, or restarting, mid-show. */
const ABSENT_POLL_MS = 60_000;
/**
 * Reads whose change a key never hears of (the topic goes to staff alone):
 * they keep their pace while the stream is up.
 */
const UNHEARD: ReadonlySet<Name> = new Set(['suggestions', 'activity']);

/** How long arrivals gather before a screen redraws with them. */
const PICTURE_DRAW_MS = 150;

/** A team picture's object URL by its content hash, once it has loaded. */
export type Pictures = (hash: string | null | undefined) => string | null;

const NO_PICTURES: Pictures = () => null;

/** What one read last did. */
export interface Source<T> {
  /** The last good answer: kept through any failure, so the screen holds
      its last frame. */
  data: T | null;
  /** The status of the last failed read, while the last read failed; 0 for
      a read that reached no server. Never the key or a message that could
      carry it. */
  failed: number | null;
  /** When (performance.now) the last read succeeded. */
  okAt: number | null;
  /** When a change was heard that no read since has answered. */
  dirtySince: number | null;
}

export interface ScreenFeed {
  contest: Source<ScreenContest>;
  show: Source<Show>;
  board: Source<BoardFeed>;
  runs: Source<RunFeed>;
  /** The MC's crib, read only by a page that asks for it. */
  crib: Source<Crib>;
  /** The director's suggestions, read only by a page that asks for them
      (a desk key). */
  suggestions: Source<Served>;
  /** The awards ceremony as revealed so far, from a contest plugin that
      serves one: a plugin that does not answers 404 (`ceremonyOffered`). */
  ceremony: Source<CeremonyFeed>;
  /** Where team feeds play from (`studio`'s `feeds` route). */
  feeds: Source<FeedSettings>;
  /** The brand kit slates bind to, as the `kit` route answers it. */
  kit: Source<unknown>;
  /** Where each team sits, as the `floor` route answers it. */
  floor: Source<unknown>;
  /** The teams at work on their screens, read only by a page that marks
      them (`withActivity`). */
  activity: Source<ActivityFeed>;
  /** The server refused the key for good: the page has stopped reading with
      it, and an overlay goes blank. A read that fails any other way keeps
      the last data instead. */
  keyRefused: boolean;
  live: LiveState;
  /** Why the feed reads on its own pace while not live. */
  liveReason: LiveReason | undefined;
  /** The board's team pictures, fetched with the key. */
  pictures: Pictures;
  /** The team pictures that fail to load, by count and status, or null
      while none does. */
  picturesFailing: string | null;
  /** One team's runs, read on demand (the team timeline). */
  teamRuns: TeamRuns;
  /** The feed token to show the relay, or null when none could be had. */
  feedToken: FeedToken;
  /** Slates by version, and the broadcast pictures they draw. */
  slates: SlateSource;
  /** Calls one of studio's contest routes (`replay/token`) with the key. */
  studio: StudioCall;
}

/** Calls studio's route `path` under the contest, with the screen's key. */
export type StudioCall = (
  path: string,
  init?: RequestInit,
) => Promise<Response>;

/** Hands out the page's current feed token (`FeedTokens`). */
export type FeedToken = () => Promise<string | null>;

/** Reads one team's runs from the contest plugin's run route. */
export interface TeamRuns {
  read: (team: number) => Promise<RunFeed>;
  /** Moves whenever the run feed is read again, so a team's runs follow. */
  version: number | null;
}

const empty = <T>(): Source<T> => ({
  data: null,
  failed: null,
  okAt: null,
  dirtySince: null,
});

type Name =
  | 'contest'
  | 'show'
  | 'board'
  | 'runs'
  | 'crib'
  | 'suggestions'
  | 'ceremony'
  | 'feeds'
  | 'kit'
  | 'floor'
  | 'activity';

class ReadFailed {
  readonly status: number;
  /** The error's code, where the answer carried one. */
  readonly code: string | null;
  constructor(status: number, code: string | null = null) {
    this.status = status;
    this.code = code;
  }
}

/** The failure `response` answers, with its code. */
async function failureOf(response: Response): Promise<ReadFailed> {
  const body: unknown = await response.json().catch(() => null);
  const code = (body as { code?: unknown } | null)?.code;
  return new ReadFailed(
    response.status,
    typeof code === 'string' ? code : null,
  );
}

/** What a board says of what it keeps from the public: a change in it asks
    the server again whether the contest's results are public. */
const holdOf = (board: BoardFeed): string =>
  JSON.stringify([
    board.held_back,
    board.holds_from_seconds ?? null,
    board.full,
    board.problem_results_hidden ?? false,
  ]);

/**
 * Everything a screen of contest `contestId` reads with broadcast key
 * `key`: the contest, the show, and the contest plugin's board and run
 * feeds. Each read is refetched when the live stream says it changed, at
 * most one in flight and one queued (`Coalescer`), and polled while the
 * stream is down. A failed read keeps the last good answer; a key the
 * server refuses for good ends every read with it (`keyRefused`). With
 * `withPictures`, it also loads every team picture the board names (a page
 * that draws no scene leaves it off); with `withCrib`, it reads the MC's
 * crib too.
 */
export function useScreenFeed(
  contestId: number,
  key: string | null,
  {
    withPictures = true,
    withCrib = false,
    withSuggestions = false,
    staffShow = false,
    withDeliveryFeeds = false,
    withActivity = false,
    withNext = false,
    onVenue,
  }: {
    withPictures?: boolean;
    withCrib?: boolean;
    /** Reads the director's suggestions too, which a desk key may. */
    withSuggestions?: boolean;
    /** Reads the show as the signed-in staff member instead of with the
        key: the desk's own part of it (who turned Auto on, who moved last)
        is served to staff alone. */
    staffShow?: boolean;
    /** Keeps the contest's delivery feeds listed even while no floor map
        reads one: the slate editor offers them. */
    withDeliveryFeeds?: boolean;
    /** Reads which teams are at work on their screens, for the mark on
        team cards and split tiles. */
    withActivity?: boolean;
    /** Reads the show again when preview changes too: for a page that
        draws, or readies, what goes on air next. */
    withNext?: boolean;
    /** Called when the venue's screens or groups change: a venue screen
        listens on the same stream to learn what to show. */
    onVenue?: () => void;
  } = {},
): ScreenFeed {
  const venueHeard = useRef(onVenue);
  venueHeard.current = onVenue;
  const withVenue = onVenue !== undefined;
  const base = useApiBasePath();
  const apiFetch = useApiFetch();
  const [feed, setFeed] = useState<
    Omit<
      ScreenFeed,
      | 'pictures'
      | 'picturesFailing'
      | 'teamRuns'
      | 'feedToken'
      | 'slates'
      | 'studio'
      | 'keyRefused'
    >
  >(() => ({
    contest: empty(),
    show: empty(),
    board: empty(),
    runs: empty(),
    crib: empty(),
    suggestions: empty(),
    ceremony: empty(),
    feeds: empty(),
    kit: empty(),
    floor: empty(),
    activity: empty(),
    live: 'polling',
    liveReason: 'connecting',
  }));
  /** The key the server refused, so a renewed one reads again. */
  const [refusedKey, setRefusedKey] = useState<string | null>(null);
  const contestType = feed.contest.data?.contest_type ?? null;
  const latest = useRef(feed);
  latest.current = feed;

  const keyedFetch = useMemo(
    () =>
      (url: string, init: RequestInit = {}) => {
        const headers = new Headers(init.headers);
        if (key) headers.set(KEY_HEADER, key);
        return apiFetch(url, {
          ...init,
          headers,
          cache: init.cache ?? 'no-store',
        });
      },
    [apiFetch, key],
  );
  // A read that hangs is cut, so it fails and is asked again.
  const keyedRead = useCallback(
    (url: string, init: RequestInit = {}) =>
      keyedFetch(url, {
        ...init,
        signal: AbortSignal.timeout(READ_TIMEOUT_MS),
      }),
    [keyedFetch],
  );

  // Team pictures: an image address cannot carry the key, so each picture
  // is fetched with it and drawn from an object URL. A hash names its bytes
  // for good, so the browser's cache may answer, and a renewed key keeps
  // the pictures loaded with the old one.
  const readRef = useRef(keyedRead);
  readRef.current = keyedRead;
  const [cache, setCache] = useState<PictureCache | null>(null);
  // A new lookup each time pictures arrive, so the screen redraws with them.
  const [pictures, setPictures] = useState<Pictures>(() => NO_PICTURES);
  const [picturesFailing, setPicturesFailing] = useState<string | null>(null);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const next = new PictureCache({
      load: async (hash) => {
        const response = await readRef.current(
          `${base}/contests/${contestId}/team-images/${hash}`,
          { cache: 'default' },
        );
        if (!response.ok) throw new ReadFailed(response.status);
        return response.blob();
      },
      toUrl: (blob) => URL.createObjectURL(blob),
      revoke: (url) => URL.revokeObjectURL(url),
      now: () => performance.now(),
      onChange: () => {
        setPicturesFailing(next.failing());
        timer ??= setTimeout(() => {
          timer = undefined;
          setPictures(
            () => (hash: string | null | undefined) => next.url(hash),
          );
        }, PICTURE_DRAW_MS);
      },
    });
    setCache(next);
    setPictures(() => NO_PICTURES);
    setPicturesFailing(null);
    return () => {
      clearTimeout(timer);
      next.close();
    };
  }, [base, contestId]);
  // The contest's broadcast pictures, for slates: fetched with the key as
  // team pictures are, and loaded only when a slate draws one.
  const [wantArtwork, setWantArtwork] = useState<SlateSource['want']>(
    () => () => {},
  );
  const [artwork, setArtwork] = useState<Pictures>(() => NO_PICTURES);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const next = new PictureCache({
      load: async (hash) => {
        const response = await readRef.current(
          `${base}/contests/${contestId}/broadcast-assets/${hash}`,
          { cache: 'default' },
        );
        if (!response.ok) throw new ReadFailed(response.status);
        return response.blob();
      },
      toUrl: (blob) => URL.createObjectURL(blob),
      revoke: (url) => URL.revokeObjectURL(url),
      now: () => performance.now(),
      onChange: () => {
        timer ??= setTimeout(() => {
          timer = undefined;
          setArtwork(() => (hash: string | null | undefined) => next.url(hash));
        }, PICTURE_DRAW_MS);
      },
    });
    // Nothing else asks for these again: a slate names its pictures once.
    const wanted = new Set<string>();
    const again = setInterval(() => next.want(wanted), PICTURE_RETRY_MS);
    setWantArtwork(() => (hashes: string[]) => {
      for (const hash of hashes) wanted.add(hash);
      next.want(hashes);
    });
    setArtwork(() => NO_PICTURES);
    return () => {
      clearInterval(again);
      clearTimeout(timer);
      next.close();
    };
  }, [base, contestId]);
  const kitBody = feed.kit.data;
  const kit = useMemo(
    () => readKit((kitBody as { kit?: unknown } | null)?.kit),
    [kitBody],
  );
  // The kit's pictures load as soon as it is read: a slate may bind to any.
  useEffect(() => {
    wantArtwork(kitPictures(kit));
  }, [wantArtwork, kit]);
  const floorBody = feed.floor.data;
  const floor = useMemo(() => readFloor(floorBody), [floorBody]);
  // Delivery feeds, read only for the floor maps drawn that ask for one.
  const [reads, setReads] = useState<DeliveryReads | null>(null);
  const [deliveryVersion, setDeliveryVersion] = useState(0);
  useEffect(() => {
    const next = new DeliveryReads({
      lookupUrl: `${base}/contests/${contestId}/feeds?kind=deliveries`,
      urlOf: (found) => `${base}/p/${found.plugin_id}${found.path}`,
      fetch: (url) => readRef.current(url),
      sleep,
      onChange: () => setDeliveryVersion((v) => v + 1),
      lookupAlways: withDeliveryFeeds,
    });
    setReads(next);
    return () => next.close();
  }, [base, contestId, withDeliveryFeeds]);
  const want = useMemo(
    () => (reads ? (plugin: string) => reads.want(plugin) : null),
    [reads],
  );
  const deliveries = useMemo<DeliveryReader | null>(
    () =>
      reads && want
        ? {
            feeds: reads.feeds,
            of: (plugin) => reads.of(plugin),
            want,
          }
        : null,
    [reads, want, deliveryVersion],
  );
  const readSlateVersion = useMemo<SlateSource['read']>(() => {
    // One version of a slate never changes: each is read once.
    const versions = new Map<string, Promise<unknown>>();
    return (id, version) => {
      const at = `${id}@${version}`;
      let read = versions.get(at);
      if (!read) {
        read = readRef
          .current(
            `${base}/p/studio/api/plugins/studio/contests/${contestId}/slates/${id}?version=${version}`,
          )
          .then(async (response) => {
            if (response.status === 404) return null;
            if (!response.ok) throw new ReadFailed(response.status);
            return response.json() as Promise<unknown>;
          });
        // A failed read is asked again next time.
        read.catch(() => versions.delete(at));
        versions.set(at, read);
      }
      return read;
    };
  }, [base, contestId]);
  const slates = useMemo<SlateSource>(
    () => ({
      read: readSlateVersion,
      artwork,
      want: wantArtwork,
      kit,
      floor,
      deliveries,
    }),
    [readSlateVersion, artwork, wantArtwork, kit, floor, deliveries],
  );
  const boardRows = feed.board.data?.rows;
  useEffect(() => {
    if (withPictures && cache && boardRows) {
      cache.want(pictureHashes(boardRows), { every: true });
    }
  }, [withPictures, cache, boardRows]);

  useEffect(() => {
    const urls: Record<Name, string | null> = {
      contest: `${base}/contests/${contestId}/spectate`,
      show: `${base}/p/studio/api/plugins/studio/contests/${contestId}/show`,
      board: contestType
        ? `${base}/p/${contestType}/api/plugins/${contestType}/contests/${contestId}/board`
        : null,
      runs: contestType
        ? `${base}/p/${contestType}/api/plugins/${contestType}/contests/${contestId}/runs`
        : null,
      crib: withCrib
        ? `${base}/p/studio/api/plugins/studio/contests/${contestId}/crib`
        : null,
      suggestions: withSuggestions
        ? `${base}/p/studio/api/plugins/studio/contests/${contestId}/suggestions`
        : null,
      ceremony: contestType
        ? `${base}/p/${contestType}/api/plugins/${contestType}/contests/${contestId}/ceremony`
        : null,
      feeds: `${base}/p/studio/api/plugins/studio/contests/${contestId}/feeds`,
      kit: `${base}/p/studio/api/plugins/studio/contests/${contestId}/kit`,
      floor: `${base}/p/studio/api/plugins/studio/contests/${contestId}/floor`,
      activity: withActivity
        ? `${base}/p/studio/api/plugins/studio/contests/${contestId}/activity`
        : null,
    };
    const update = (name: Name, change: (source: Source<never>) => object) =>
      setFeed((current) => ({
        ...current,
        [name]: { ...current[name], ...change(current[name] as Source<never>) },
      }));

    /** Whether `name` is read with the key, not as signed-in staff. */
    const keyed = (name: Name) => !(name === 'show' && staffShow);
    let refused = false;
    /** The server refused the key: nothing asks with it again. */
    const refuse = () => {
      refused = true;
      stops.splice(0).forEach((stop) => stop());
      setRefusedKey(key);
      setFeed((current) => ({ ...current, live: 'polling' }));
      for (const name of (Object.keys(urls) as Name[]).filter(keyed)) {
        update(name, () => ({ failed: 401 }));
      }
    };
    let held: string | null = null;

    const readers = {} as Record<Name, Coalescer>;
    for (const name of Object.keys(urls) as Name[]) {
      const url = urls[name];
      readers[name] = new Coalescer(async () => {
        if (!url || (refused && keyed(name))) return;
        const startedAt = performance.now();
        try {
          const response = await (keyed(name)
            ? keyedRead(url)
            : apiFetch(url, {
                cache: 'no-store',
                signal: AbortSignal.timeout(READ_TIMEOUT_MS),
              }));
          if (!response.ok) throw await failureOf(response);
          const data: unknown = await response.json();
          update(name, (source) => ({
            data,
            failed: null,
            okAt: performance.now(),
            dirtySince:
              source.dirtySince !== null && source.dirtySince > startedAt
                ? source.dirtySince
                : null,
          }));
          if (name === 'board') {
            const was = held;
            held = holdOf(data as BoardFeed);
            if (was !== null && was !== held) heard('feeds');
          }
        } catch (error) {
          if (
            keyed(name) &&
            error instanceof ReadFailed &&
            error.status === 401 &&
            error.code === KEY_REFUSED
          ) {
            refuse();
            return;
          }
          update(name, () => ({
            failed: error instanceof ReadFailed ? error.status : 0,
          }));
        }
      });
    }
    const heard = (name: Name) => {
      update(name, (source) => ({
        dirtySince: source.dirtySince ?? performance.now(),
      }));
      readers[name].request();
    };

    // The stream: what changed, as it changes.
    const connection = new LiveConnection(base, {
      contest: contestId,
      fetch: keyedFetch,
      sleep,
      // A browser source in OBS may report itself hidden while it is on
      // air; a screen listens whatever it reports.
      visibility: { shown: () => true, onChange: () => () => {} },
    });
    const channel = contestChannel(contestId) ?? 'site';
    const stops = [
      connection.subscribe(channel, 'studio.show', () => heard('show')),
      ...(withNext
        ? [connection.subscribe(channel, 'studio.preview', () => heard('show'))]
        : []),
      connection.subscribe(channel, 'studio.feeds', () => heard('feeds')),
      connection.subscribe(channel, 'studio.kit', () => heard('kit')),
      ...(withCrib
        ? [connection.subscribe(channel, 'studio.crib', () => heard('crib'))]
        : []),
      ...(withVenue
        ? [
            connection.subscribe(channel, 'studio.venue', () =>
              venueHeard.current?.(),
            ),
          ]
        : []),
      ...(contestType
        ? [
            connection.subscribe(channel, `${contestType}.board`, () => {
              heard('board');
              heard('runs');
            }),
            connection.subscribe(channel, `${contestType}.ceremony`, () =>
              heard('ceremony'),
            ),
          ]
        : []),
      connection.subscribe(channel, 'contest', () => {
        heard('contest');
        // A new end, or a pause, moves when results are public.
        heard('feeds');
      }),
      connection.onState(() => {
        setFeed((current) => ({
          ...current,
          live: connection.getState(),
          liveReason: connection.getStatus(channel).reason,
        }));
        // A revoked key ends its stream: a read says at once whether it was.
        if (connection.getState() !== 'live') readers.show.request();
      }),
    ];

    // The poll: every read now, then on its own pace.
    const controller = new AbortController();
    for (const name of Object.keys(urls) as Name[]) {
      readers[name].request();
      void (async () => {
        while (!controller.signal.aborted && !(refused && keyed(name))) {
          const live = connection.getState() === 'live';
          const absent =
            name === 'ceremony' && latest.current.ceremony.failed === 404;
          await sleep(
            absent
              ? ABSENT_POLL_MS
              : live && !UNHEARD.has(name)
                ? LIVE_POLL_MS
                : POLL_MS[name],
            controller.signal,
          );
          if (!controller.signal.aborted) readers[name].request();
        }
      })();
    }
    return () => {
      controller.abort();
      stops.forEach((stop) => stop());
      Object.values(readers).forEach((reader) => reader.stop());
    };
  }, [
    apiFetch,
    base,
    contestId,
    contestType,
    key,
    keyedFetch,
    keyedRead,
    staffShow,
    withActivity,
    withCrib,
    withNext,
    withSuggestions,
    withVenue,
  ]);

  const read = useCallback(
    async (team: number): Promise<RunFeed> => {
      if (!contestType) throw new ReadFailed(0);
      const response = await keyedRead(
        `${base}/p/${contestType}/api/plugins/${contestType}/contests/${contestId}/runs?user_id=${team}`,
      );
      if (!response.ok) throw new ReadFailed(response.status);
      return (await response.json()) as RunFeed;
    },
    [keyedRead, base, contestType, contestId],
  );
  const version = feed.runs.okAt;
  const teamRuns = useMemo(() => ({ read, version }), [read, version]);
  const feedToken = useMemo<FeedToken>(() => {
    const tokens = new FeedTokens(
      async () => {
        const response = await keyedRead(
          `${base}/p/studio/api/plugins/studio/contests/${contestId}/feeds/token`,
        );
        if (!response.ok) throw new ReadFailed(response.status);
        return (await response.json()) as IssuedToken;
      },
      () => performance.now(),
    );
    return () => tokens.get();
  }, [keyedRead, base, contestId]);
  const studio = useCallback<StudioCall>(
    (path, init) =>
      keyedFetch(
        `${base}/p/studio/api/plugins/studio/contests/${contestId}/${path}`,
        init,
      ),
    [keyedFetch, base, contestId],
  );
  const keyRefused = key !== null && refusedKey === key;
  return useMemo(
    () => ({
      ...feed,
      keyRefused,
      pictures,
      picturesFailing,
      teamRuns,
      feedToken,
      slates,
      studio,
    }),
    [
      feed,
      keyRefused,
      pictures,
      picturesFailing,
      teamRuns,
      feedToken,
      slates,
      studio,
    ],
  );
}

/**
 * Whether the contest's plugin serves a ceremony feed: unknown (null) until
 * the first read answers, false once it answers 404.
 */
export function ceremonyOffered(feed: ScreenFeed): boolean | null {
  if (feed.ceremony.data) return true;
  if (feed.ceremony.failed === 404) return false;
  return null;
}

/**
 * How old the newest contest data on screen is, in milliseconds: while the
 * stream is up, how long a heard change has waited for its read; while it
 * is down, how long since the board was last read.
 */
export function dataAgeMs(feed: ScreenFeed, now: number): number | null {
  const sources = [feed.board, ...given(feed.runs)];
  if (sources.some((source) => source.okAt === null)) return null;
  if (feed.live === 'live') {
    const waiting = sources
      .map((source) => source.dirtySince)
      .filter((since): since is number => since !== null);
    return waiting.length ? Math.round(now - Math.min(...waiting)) : 0;
  }
  return Math.round(
    now - Math.min(...sources.map((source) => source.okAt ?? now)),
  );
}

/**
 * Where a team's screen would be drawn: on the `stream` (the program
 * overlay and the console's panes), or in the `hall` (a venue
 * screen in contestants' sight).
 */
export type ScreenSurface = 'stream' | 'hall';

/**
 * Whether team screens may be drawn on `surface` now: the one gate every
 * surface that can draw a team's screen asks. At server time `nowMs` and
 * `performance.now()` `perfNow`.
 *
 * On the stream: only while the server says the contest's results are public
 * and the page's live board read, never a board a held show keeps, holds
 * nothing from the public either (`screensAllowed`), so an answer that is
 * missing, stale or failed to load counts as held. Staff letting
 * screens on air while results are hidden (`screens_while_held`) allows
 * them throughout.
 *
 * In the hall: only once the contest has ended and staff let screens on
 * air; the server issues a venue screen's key no more than webcams before.
 */
export function screensOnAir(
  feed: ScreenFeed,
  nowMs: number,
  perfNow: number,
  surface: ScreenSurface,
): boolean {
  const contest = feed.contest.data;
  const whileHeld = feed.feeds.data?.screens_while_held ?? false;
  if (surface === 'hall') {
    return (
      whileHeld && !!contest && contestClock(contest, nowMs).state === 'ended'
    );
  }
  if (whileHeld) return true;
  const board = feed.board.data;
  if (!board || !contest || feed.board.okAt === null) return false;
  const current = [feed.board, feed.feeds].every(
    (read) =>
      notUpdatingFor([read], feed.live === 'live', perfNow, perfNow) === null,
  );
  const clock = contestClock(contest, nowMs, board.holds_from_seconds);
  return screensAllowed(
    feed.feeds.data?.results ?? null,
    board.held_back || hidesResults(board),
    { agoMs: perfNow - feed.board.okAt, current },
    clock.elapsedMs,
    board.holds_from_seconds,
  );
}
