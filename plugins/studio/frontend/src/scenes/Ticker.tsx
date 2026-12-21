import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Swap, useKept } from '@broccoli/web-sdk/motion';
import { useMemo, useRef } from 'react';

import { runLook } from '../cells.ts';
import { onScreen, type QueueEntry } from '../feed/queue.ts';
import type { BoardFeed, BoardRow, FeedRun, RunFeed } from '../feed/types.ts';

/**
 * The runs on the ticker (`feed/queue.ts`), moved on once a second. A held
 * frame keeps the runs it shows: the queue reads the feed, the time and the
 * pin it had when the hold began.
 */
function useRunQueue(
  feed: RunFeed,
  now: number,
  held: boolean,
  pinned: number | null,
): QueueEntry[] {
  const second = Math.floor(now / 1000);
  const shown = useRef({ feed, second, pinned });
  if (!held) shown.current = { feed, second, pinned };
  const at = shown.current;
  return useMemo(
    () => onScreen(at.feed, at.second * 1000, at.pinned),
    [at.feed, at.second, at.pinned],
  );
}

/** The team's name as the ticker shows it: its school's short name first,
    unless the name already carries it. */
function teamName(run: FeedRun, row: BoardRow | undefined): string {
  const school = row?.short_name?.trim();
  if (!school || run.display_name.startsWith(school)) return run.display_name;
  return `${school}: ${run.display_name}`;
}

/**
 * The runs worth seeing, newest on top: a pending run, then its verdict,
 * each with its team's place and count from the public board. While the
 * board holds results back, a run says only that it was submitted.
 */
export function Ticker({
  feed,
  board,
  now,
  held = false,
  pinned = null,
}: {
  feed: RunFeed;
  board: BoardFeed | null;
  /** Server time, epoch milliseconds. */
  now: number;
  /** The frame is held: the ticker keeps what it shows. */
  held?: boolean;
  /** The run the director keeps on the ticker. */
  pinned?: number | null;
}) {
  const { t } = useTranslation();
  const runs = useRunQueue(feed, now, held, pinned);
  const kept = useKept(runs, (entry) => entry.run.id);
  const rows = useMemo(
    () => new Map((board?.rows ?? []).map((row) => [row.user_id, row])),
    [board],
  );
  // No runs yet, as before the start: no panel, rather than a bare head.
  if (kept.length === 0) return null;
  return (
    <div className="panel ticker">
      <div className="head">
        <Swap
          value={
            feed.held_back
              ? t('studio.screen.ticker.held')
              : t('studio.screen.ticker.latest')
          }
        />
      </div>
      {kept.map(({ item: { run }, arrived, leaving, gone }) => {
        const look = runLook(run, feed.held_back);
        const row = rows.get(run.user_id);
        return (
          <div
            key={run.id}
            className={`item${
              leaving ? ' out' : arrived ? ' new' : ''
            }${run.id === pinned ? ' pinned' : ''}`}
            aria-hidden={leaving || undefined}
            onAnimationEnd={(event) => {
              if (leaving && event.target === event.currentTarget) gone();
            }}
          >
            <div className="rank">
              <Swap value={row?.rank} />
            </div>
            <div className={`cell ${look.kind}`}>{run.label}</div>
            <div className="who">
              <span className="name">{teamName(run, row)}</span>
              <span className="line">
                <span
                  className={`what${look.kind === 'ok' || look.kind === 'first' ? ' ok' : ''}`}
                >
                  <Swap
                    value={
                      look.score !== undefined
                        ? t('studio.screen.run.scored', { score: look.score })
                        : t(`studio.screen.run.${look.says}`)
                    }
                  />
                </span>
                {row?.score !== undefined ? (
                  <span className="count">
                    <Swap
                      value={t('studio.screen.ticker.points', {
                        count: row.score,
                      })}
                    />
                  </span>
                ) : row?.solved !== undefined ? (
                  <span className="count">
                    <Swap
                      value={t('studio.screen.ticker.solved', {
                        count: row.solved,
                      })}
                    />
                  </span>
                ) : null}
              </span>
            </div>
          </div>
        );
      })}
    </div>
  );
}
