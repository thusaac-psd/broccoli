import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Faces, Swap } from '@broccoli/web-sdk/motion';
import { type ReactNode, useEffect, useRef, useState } from 'react';

import { boardCell } from '../cells.ts';
import type { BoardFeed, BoardRow } from '../feed/types.ts';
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

/**
 * One team feed in `slot`: the video once it plays, `fallback` (the team
 * photo or a tile) until then and whenever it drops. Under the full feed
 * its small copy plays, scaled up, until the full one has faded in over it:
 * with on-demand feeds a cut to a cold team shows the small copy for the
 * second its machine takes to warm, never black, and the full feed is
 * asked for again quickly meanwhile. Nothing on air says a feed is down;
 * `data-state` tells the console (`small` while the small copy stands in).
 */
export function Feed({
  url,
  token,
  slot,
  fallback,
  children,
  inset = false,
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
}) {
  const full = useRef<HTMLVideoElement>(null);
  const small = useRef<HTMLVideoElement>(null);
  const [state, setState] = useState<FeedState>('connecting');
  const [smallState, setSmallState] = useState<FeedState>('connecting');
  const [smallOn, setSmallOn] = useState(true);
  useEffect(() => {
    const el = full.current;
    if (!url || !el) return;
    return playWhep(url, el, setState, token, true);
  }, [url, token]);
  // The small copy stands in until the full feed has faded in over it, and
  // again whenever the full feed drops. A full feed drawn with no fade
  // (no transition on its opacity) is in at once.
  useEffect(() => {
    if (state !== 'playing') {
      setSmallOn(true);
      return;
    }
    const el = full.current;
    if (el && !fades(el)) setSmallOn(false);
  }, [state]);
  const smallUrl = url ? smallCopyOf(url) : null;
  useEffect(() => {
    const el = small.current;
    if (!smallUrl || !smallOn || !el) return;
    const stop = playWhep(smallUrl, el, setSmallState, token);
    return () => {
      stop();
      setSmallState('connecting');
    };
  }, [smallUrl, smallOn, token]);
  const shown = !url
    ? 'none'
    : state === 'playing'
      ? 'playing'
      : smallState === 'playing'
        ? 'small'
        : state;
  return (
    <div
      className={inset ? 'feed inset' : 'feed'}
      data-state={shown}
      style={{ left: slot.x, top: slot.y, width: slot.w, height: slot.h }}
    >
      {url ? (
        <>
          <video ref={small} className="small" muted autoPlay playsInline />
          <video
            ref={full}
            className="full"
            muted
            autoPlay
            playsInline
            onTransitionEnd={(event) => {
              if (event.propertyName === 'opacity' && state === 'playing')
                setSmallOn(false);
            }}
          />
        </>
      ) : null}
      {shown !== 'playing' && shown !== 'small' ? (
        <div className="fallback">{fallback}</div>
      ) : null}
      {children}
    </div>
  );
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
          <b>{row.score}</b>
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
            {withCam && kind === 'screen' ? (
              <Feed
                key="cam"
                url={address(row, 'cam')}
                token={token}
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
              <Swap value={row.score} />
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
