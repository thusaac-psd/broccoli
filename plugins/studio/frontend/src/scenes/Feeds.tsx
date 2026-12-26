import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Faces, Swap } from '@broccoli/web-sdk/motion';
import {
  type ReactNode,
  type TransitionEvent,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import { boardCell, scoreText } from '../cells.ts';
import { feedVideo } from '../feed/early.ts';
import type { BoardFeed, BoardRow } from '../feed/types.ts';
import { EarlyFeedsContext } from '../feed/use-early-feeds.ts';
import type { FeedToken, Pictures } from '../feed/use-screen-feed.ts';
import {
  type FeedKind,
  type FeedState,
  playWhep,
  smallCopyOf,
} from '../feed/whep.ts';
import { insetOf, type Slot, SPLIT_AREA, splitSlots } from '../split.ts';
import { hasResult, placeOf } from '../standing.ts';
import { WorkingMark } from './TeamCard.tsx';

/** A team feed's address, or null where no relay is set. */
export type FeedAddress = (row: BoardRow, kind: FeedKind) => string | null;

/** A warm feed plays within this of being asked for, on the relay's LAN:
    only after it does a slot ask for the small copy, so a cut to a warm
    team never shows it. */
export const SMALL_GRACE_MS = 300;
/** How long the last picture of a full feed that dropped holds for its
    small copy before it fades to whatever is under it. */
export const HOLD_MS = 1_000;

/**
 * One team feed in `slot`, layered over `fallback` (the team photo or a
 * tile), which stays under it until a video has faded in over it. No layer
 * ever comes or goes in one frame: each video fades in from nothing once it
 * plays, and a feed that drops leaves its last picture, which fades out
 * over what is under it.
 *
 * Where the machines send small copies (`copies`), a slot whose full feed
 * has not played within `SMALL_GRACE_MS` plays its small copy, scaled up,
 * until the full one has faded in over it: with on-demand feeds a cut to a
 * cold team shows the small copy for the second its machine takes to warm,
 * and the full feed is asked for again quickly meanwhile. A full feed that
 * drops on air asks for its small copy at once and holds its last picture
 * until the small copy is in. A full feed the page already plays early
 * (`EarlyFeedsContext`) is on from the slot's first frame, moving, with no
 * fade. Nothing on air says a feed is down;
 * `data-state` tells the console (`small` while the small copy stands in).
 */
export function Feed({
  url,
  token,
  slot,
  fallback,
  children,
  inset = false,
  copies = false,
}: {
  url: string | null;
  /** The feed token to show the relay. */
  token?: FeedToken;
  slot: Slot;
  fallback: ReactNode;
  /** Drawn over the feed: its name bar. */
  children?: ReactNode;
  /** A small feed drawn over another, framed. */
  inset?: boolean;
  /** The machines send each feed's small copy. */
  copies?: boolean;
}) {
  const early = useContext(EarlyFeedsContext);
  const fullBox = useRef<HTMLDivElement>(null);
  const full = useRef<HTMLVideoElement | null>(null);
  const small = useRef<HTMLVideoElement>(null);
  const still = useRef<HTMLCanvasElement>(null);
  // The page plays this feed already: the slot opens on it.
  const [warm] = useState(() => !!url && !!early?.ready(url));
  const [state, setState] = useState<FeedState>(
    warm ? 'playing' : 'connecting',
  );
  const [smallState, setSmallState] = useState<FeedState>('connecting');
  const [smallOn, setSmallOn] = useState(false);
  // Each video has faded all the way in: whatever is under it is hidden.
  const [fullIn, setFullIn] = useState(warm);
  const [smallIn, setSmallIn] = useState(false);
  const [held, setHeld] = useState(false);
  const smallUrl = url && copies ? smallCopyOf(url) : null;
  const fullShown = state === 'playing';
  // The small copy was on when the full feed began to play: it stays under
  // the full one's fade. One that comes later is never shown.
  const [smallUnder, setSmallUnder] = useState(false);
  const smallShown =
    smallOn &&
    smallState === 'playing' &&
    !fullIn &&
    (!fullShown || smallUnder);

  // A layout effect: an early feed is in its slot before the slot is first
  // painted, and before the page closes the early feeds nobody took.
  useLayoutEffect(() => {
    const box = fullBox.current;
    if (!url || !box) return;
    const onLeave = () => {
      if (el.classList.contains('in')) setHeld(keep(el, still.current));
    };
    const taken = early?.take(url, { onState: setState, onLeave });
    const el = taken?.video ?? feedVideo();
    el.className = taken ? 'full in' : 'full';
    full.current = el;
    box.append(el);
    const stop =
      taken?.stop ?? playWhep(url, el, setState, token, true, onLeave);
    return () => {
      stop();
      el.remove();
      full.current = null;
    };
  }, [early, url, token]);
  useLayoutEffect(() => {
    full.current?.classList.toggle('in', fullShown);
  }, [fullShown]);
  // The small copy is asked for once the full feed is late, at once when it
  // drops, and stopped once the full one is in over it.
  const played = useRef(false);
  const smallPlaying = smallOn && smallState === 'playing';
  // Read only as the full feed starts or stops: a small copy that plays
  // after it started stays out.
  useEffect(() => {
    setSmallUnder(fullShown && smallPlaying);
  }, [fullShown]);
  useEffect(() => {
    if (fullShown) {
      played.current = true;
      if (fullIn || !(smallUnder || smallPlaying)) setSmallOn(false);
      return;
    }
    if (!smallUrl) return;
    if (played.current) {
      setSmallOn(true);
      return;
    }
    const timer = setTimeout(() => setSmallOn(true), SMALL_GRACE_MS);
    return () => clearTimeout(timer);
  }, [fullShown, fullIn, smallUnder, smallUrl]);
  useEffect(() => {
    const el = small.current;
    if (!smallUrl || !smallOn || !el) return;
    const stop = playWhep(smallUrl, el, setSmallState, token, false, () => {
      if (
        el.classList.contains('in') &&
        !full.current?.classList.contains('in')
      )
        setHeld(keep(el, still.current));
    });
    return () => {
      stop();
      setSmallState('connecting');
    };
  }, [smallUrl, smallOn, token]);
  // A video that leaves is no longer in; one drawn with no fade is in at
  // once.
  useEffect(() => {
    if (!fullShown) setFullIn(false);
    else if (full.current && !fades(full.current)) setFullIn(true);
  }, [fullShown]);
  useEffect(() => {
    if (!smallShown) setSmallIn(false);
    else if (small.current && !fades(small.current)) setSmallIn(true);
  }, [smallShown]);
  // A held picture fades once a video is in over or under it, or once its
  // small copy has had its time.
  useEffect(() => {
    if (!held) return;
    if ((fullShown && fullIn) || smallIn || !smallUrl) {
      setHeld(false);
      return;
    }
    const timer = setTimeout(() => setHeld(false), HOLD_MS);
    return () => clearTimeout(timer);
  }, [held, fullShown, fullIn, smallIn, smallUrl]);

  const shown = !url
    ? 'none'
    : fullShown
      ? 'playing'
      : smallState === 'playing' && smallOn
        ? 'small'
        : state;
  // A video is in once its fade to full has ended.
  const fadedIn =
    (on: boolean, set: (value: boolean) => void) =>
    (event: TransitionEvent) => {
      if (event.propertyName === 'opacity' && on) set(true);
    };
  return (
    <div
      className={inset ? 'feed inset' : 'feed'}
      data-state={shown}
      style={{ left: slot.x, top: slot.y, width: slot.w, height: slot.h }}
    >
      {fullIn || smallIn ? null : <div className="fallback">{fallback}</div>}
      {url ? (
        <>
          {smallUrl ? (
            <video
              ref={small}
              className={smallShown ? 'small in' : 'small'}
              muted
              autoPlay
              playsInline
              onTransitionEnd={fadedIn(smallShown, setSmallIn)}
            />
          ) : null}
          <canvas ref={still} className={held ? 'still held' : 'still'} />
          <div ref={fullBox} onTransitionEnd={fadedIn(fullShown, setFullIn)} />
        </>
      ) : null}
      {children}
    </div>
  );
}

/** Draws the picture in `video` onto `still` as the slot shows it,
    contained on black, and shows it at once; true once drawn. */
function keep(video: HTMLVideoElement, still: HTMLCanvasElement | null) {
  if (!still || !video.videoWidth) return false;
  const w = Math.max(1, still.offsetWidth);
  const h = Math.max(1, still.offsetHeight);
  still.width = w;
  still.height = h;
  const draw = still.getContext('2d');
  if (!draw) return false;
  draw.fillStyle = '#000';
  draw.fillRect(0, 0, w, h);
  const scale = Math.min(w / video.videoWidth, h / video.videoHeight);
  const vw = video.videoWidth * scale;
  const vh = video.videoHeight * scale;
  draw.drawImage(video, (w - vw) / 2, (h - vh) / 2, vw, vh);
  // Shown in this frame, before the video is cleared.
  still.classList.add('held');
  return true;
}

/** Whether `video` fades its opacity in: a transition on it that takes
    time. */
function fades(video: HTMLVideoElement): boolean {
  const style = getComputedStyle(video);
  const properties = style.transitionProperty.split(',').map((p) => p.trim());
  const durations = style.transitionDuration.split(',');
  return properties.some(
    (property, i) =>
      (property === 'opacity' || property === 'all') &&
      parseFloat(durations[i % durations.length] ?? '0') > 0,
  );
}

/** What stands in for a feed: the team photo, else the school logo on
    the panel, else the panel alone. */
export function FeedFallback({
  row,
  pictures,
}: {
  row: BoardRow | null;
  pictures: Pictures;
}) {
  const photo = row ? pictures(row.photo_hash) : null;
  if (photo) return <img src={photo} alt="" />;
  const logo = row ? pictures(row.logo_hash) : null;
  return logo ? <img className="emblem" src={logo} alt="" /> : null;
}

/** A team's name and standing along the foot of its feed. */
export function NameBar({ row, held }: { row: BoardRow; held: boolean }) {
  const { t } = useTranslation();
  const school = row.short_name?.trim() || row.organization?.trim();
  return (
    <div className="namebar">
      <span className="rank">{placeOf(row) ?? ''}</span>
      <span className="who">
        {school && !row.display_name.startsWith(school) ? (
          <span className="school">{school}</span>
        ) : null}
        <span className="name">{row.display_name}</span>
      </span>
      <span className="count">
        {!hasResult(row) ? null : row.score !== undefined ? (
          <b>{scoreText(row.score)}</b>
        ) : (
          <>
            <b>{row.solved ?? 0}</b>
            <span className="pen">{row.penalty_minutes ?? 0}</span>
          </>
        )}
        {held ? (
          <span className="frozen">{t('studio.screen.board.held')}</span>
        ) : null}
      </span>
    </div>
  );
}

/** A rectangle as inline style. */
const place = (slot: Slot) => ({
  left: slot.x,
  top: slot.y,
  width: slot.w,
  height: slot.h,
});

/** The most problems whose tiles carry their letter: past it, the tiles
    are colour alone, so none is drawn under 28px. */
const LETTERED = { 4: 15, 8: 13 } as const;

/**
 * Up to eight teams side by side over one backing panel, each team's panel
 * playing its `kind` of feed with a plate of its standing: rank, logo,
 * name, school, count and a tile per problem. A team off the board leaves
 * its panel empty, so the others never move.
 */
export function Split({
  board,
  teams,
  kind,
  address,
  token,
  pictures,
  withCam = false,
  working,
  copies = false,
}: {
  board: BoardFeed;
  teams: number[];
  /** The feed token to show the relay. */
  token?: FeedToken;
  /** The screen only where it may go on air (`screensOnAir`). */
  kind: FeedKind;
  address: FeedAddress;
  pictures: Pictures;
  /** Each screen carries its team's webcam in its corner. */
  withCam?: boolean;
  /** The teams at work on their screens, marked in the top corner of
      their panels, where the plate's names keep their room. */
  working?: ReadonlySet<number>;
  /** The machines send each feed's small copy. */
  copies?: boolean;
}) {
  const cells = splitSlots(teams.length);
  const size = cells.length === 4 ? 4 : 8;
  const rows = new Map(board.rows.map((row) => [row.user_id, row]));
  const lettered = board.problems.length <= LETTERED[size];
  return (
    <div className={`split n${size}`}>
      <div className="backing" style={place(SPLIT_AREA)} />
      {cells.map(({ cell, video }, i) => {
        const row = teams[i] !== undefined ? rows.get(teams[i]!) : undefined;
        if (!row) {
          return (
            <div
              key={`empty-${i}`}
              className="feed"
              data-state="empty"
              style={place(cell)}
            />
          );
        }
        return (
          <div key={row.user_id} className="slot" data-team={row.user_id}>
            <Plate
              row={row}
              board={board}
              cell={cell}
              pictures={pictures}
              lettered={lettered}
            />
            <Feed
              key={kind}
              url={address(row, kind)}
              token={token}
              copies={copies}
              slot={video}
              fallback={<FeedFallback row={row} pictures={pictures} />}
            />
            <Faces
              id={working?.has(row.user_id) ? 'working' : null}
              className="working-corner pop"
              style={{ left: video.x + 8, top: video.y + 8 }}
            >
              <WorkingMark />
            </Faces>
            {withCam ? (
              <Feed
                key="cam"
                url={address(row, 'cam')}
                token={token}
                copies={copies}
                slot={insetOf(video)}
                fallback={null}
                inset
              />
            ) : null}
          </div>
        );
      })}
    </div>
  );
}

/** A team's plate in its split panel: everything but the video. */
function Plate({
  row,
  board,
  cell,
  pictures,
  lettered,
}: {
  row: BoardRow;
  board: BoardFeed;
  cell: Slot;
  pictures: Pictures;
  lettered: boolean;
}) {
  const { t } = useTranslation();
  const logo = pictures(row.logo_hash);
  const school = row.organization?.trim() || row.short_name?.trim();
  return (
    <div className="plate" style={place(cell)}>
      <div className="rank">
        <Swap value={placeOf(row)} />
      </div>
      <div className="logo">{logo ? <img src={logo} alt="" /> : null}</div>
      <div className="name">{row.display_name}</div>
      <div className="meta">
        <span className="school">{school}</span>
        <span className="count">
          {board.held_back ? (
            <span className="frozen">{t('studio.screen.board.held')}</span>
          ) : null}
          {!hasResult(row) ? null : row.score !== undefined ? (
            <b>
              <Swap value={scoreText(row.score)} />
            </b>
          ) : (
            <>
              <b>
                <Swap value={row.solved ?? 0} />
              </b>
              <span className="pen">
                <Swap value={row.penalty_minutes ?? 0} />
              </span>
            </>
          )}
        </span>
      </div>
      <div className={lettered ? 'tiles' : 'tiles dense'}>
        {board.problems.map((problem, j) => {
          const cellState = row.cells[j];
          const look = cellState ? boardCell(cellState) : null;
          return (
            <div
              key={problem.id}
              className={`cell ${look?.kind ?? 'none'}`}
              data-problem={problem.label}
            >
              {lettered ? problem.label : null}
            </div>
          );
        })}
      </div>
    </div>
  );
}
