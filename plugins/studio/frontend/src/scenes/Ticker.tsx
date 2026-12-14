import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useEffect, useRef } from 'react';

import { runLook } from '../cells.ts';
import type { RunFeed } from '../feed/types.ts';

/** Runs the ticker shows: as many as fill the space above the MC's frame. */
export const TICKER_RUNS = 8;

/**
 * The latest runs, newest on top: a pending run, then its verdict. While
 * the board holds results back, a run says only that it was submitted.
 */
export function Ticker({ feed }: { feed: RunFeed }) {
  const { t } = useTranslation();
  const runs = feed.runs.slice(0, TICKER_RUNS);
  // A run that arrives slides in; the first list on screen does not.
  const known = useRef<Set<number> | null>(null);
  const fresh = known.current;
  useEffect(() => {
    known.current = new Set(feed.runs.map((run) => run.id));
  }, [feed]);
  return (
    <div className="panel ticker">
      <div className="head">
        {feed.held_back
          ? t('studio.screen.ticker.held')
          : t('studio.screen.ticker.latest')}
      </div>
      {runs.map((run) => {
        const look = runLook(run, feed.held_back);
        return (
          <div
            key={run.id}
            className={`item${fresh && !fresh.has(run.id) ? ' new' : ''}`}
          >
            <div className={`cell ${look.kind}`}>{run.label}</div>
            <div className="who">{run.display_name}</div>
            <div
              className={`what${look.kind === 'ok' || look.kind === 'first' ? ' ok' : ''}`}
            >
              {look.score !== undefined
                ? t('studio.screen.run.scored', { score: look.score })
                : t(`studio.screen.run.${look.says}`)}
            </div>
          </div>
        );
      })}
    </div>
  );
}
