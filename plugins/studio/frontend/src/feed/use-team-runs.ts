import { useEffect, useState } from 'react';

import type { RunFeed } from './types.ts';
import type { TeamRuns } from './use-screen-feed.ts';

/**
 * `team`'s runs, read again whenever the run feed is, and kept while the
 * frame is `held`. A failed read keeps what was read before, and the card
 * draws from the latest runs meanwhile.
 */
export function useTeamRuns(
  source: TeamRuns | undefined,
  team: number,
  held: boolean,
): RunFeed | null {
  const [got, setGot] = useState<{ team: number; feed: RunFeed } | null>(null);
  const read = source?.read;
  const version = held ? null : (source?.version ?? null);
  useEffect(() => {
    if (!read || held) return;
    let live = true;
    read(team).then(
      (feed) => {
        if (live) setGot({ team, feed });
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [read, team, version, held]);
  return got?.team === team ? got.feed : null;
}
