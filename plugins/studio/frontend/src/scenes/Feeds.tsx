import { useTranslation } from '@broccoli/web-sdk/i18n';
import { type ReactNode, useEffect, useRef, useState } from 'react';

import type { BoardFeed, BoardRow } from '../feed/types.ts';
import type { Pictures } from '../feed/use-screen-feed.ts';
import { type FeedKind, type FeedState, playWhep } from '../feed/whep.ts';
import { type Slot, splitSlots } from '../split.ts';

/** A team feed's address, or null where no relay is set. */
export type FeedAddress = (row: BoardRow, kind: FeedKind) => string | null;

/**
 * One team feed in `slot`: the video once it plays, `fallback` (the team
 * photo or a tile) until then and whenever it drops. Nothing on air says
 * a feed is down; `data-state` tells the console.
 */
export function Feed({
  url,
  slot,
  fallback,
  children,
}: {
  url: string | null;
  slot: Slot;
  fallback: ReactNode;
  /** Drawn over the feed: its name bar. */
  children?: ReactNode;
}) {
  const video = useRef<HTMLVideoElement>(null);
  const [state, setState] = useState<FeedState>('connecting');
  useEffect(() => {
    const el = video.current;
    if (!url || !el) return;
    return playWhep(url, el, setState);
  }, [url]);
  const shown = url ? state : 'none';
  return (
    <div
      className="feed"
      data-state={shown}
      style={{ left: slot.x, top: slot.y, width: slot.w, height: slot.h }}
    >
      {url ? <video ref={video} muted autoPlay playsInline /> : null}
      {shown !== 'playing' ? <div className="fallback">{fallback}</div> : null}
      {children}
    </div>
  );
}

/** What stands in for a feed: the team photo, or a plain tile. */
export function FeedFallback({
  row,
  pictures,
}: {
  row: BoardRow | null;
  pictures: Pictures;
}) {
  const photo = row ? pictures(row.photo_hash) : null;
  return photo ? <img src={photo} alt="" /> : null;
}

/** A team's name and standing along the foot of its feed. */
export function NameBar({ row, held }: { row: BoardRow; held: boolean }) {
  const { t } = useTranslation();
  const school = row.short_name?.trim() || row.organization?.trim();
  return (
    <div className="namebar">
      <span className="rank">{row.rank ?? '–'}</span>
      <span className="who">
        {school && !row.display_name.startsWith(school) ? (
          <span className="school">{school}</span>
        ) : null}
        <span className="name">{row.display_name}</span>
      </span>
      <span className="count">
        {row.score !== undefined ? (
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

/**
 * Up to eight teams side by side, each slot playing the team's screen, or
 * its webcam while the board holds results back, since a screen in the
 * freeze could show a result. A team off the board leaves its slot dark,
 * so the others never move.
 */
export function Split({
  board,
  teams,
  address,
  pictures,
}: {
  board: BoardFeed;
  teams: number[];
  address: FeedAddress;
  pictures: Pictures;
}) {
  const slots = splitSlots(teams.length);
  const rows = new Map(board.rows.map((row) => [row.user_id, row]));
  const kind: FeedKind = board.held_back ? 'cam' : 'screen';
  return (
    <div className={`split n${slots.length}`}>
      {slots.map((slot, i) => {
        const row = teams[i] !== undefined ? rows.get(teams[i]!) : undefined;
        if (!row) {
          return (
            <div
              key={`empty-${i}`}
              className="feed"
              data-state="empty"
              style={{
                left: slot.x,
                top: slot.y,
                width: slot.w,
                height: slot.h,
              }}
            />
          );
        }
        return (
          <Feed
            key={`${row.user_id}-${kind}`}
            url={address(row, kind)}
            slot={slot}
            fallback={<FeedFallback row={row} pictures={pictures} />}
          >
            <NameBar row={row} held={board.held_back} />
          </Feed>
        );
      })}
    </div>
  );
}
