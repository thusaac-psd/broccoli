import { createContext, useEffect, useState } from 'react';

import { EarlyFeeds } from './early.ts';
import type { FeedToken } from './use-screen-feed.ts';

/** The page's early feeds, for the slots that may take one over; null on a
    page that plays none early. */
export const EarlyFeedsContext = createContext<EarlyFeeds | null>(null);

/**
 * Plays `urls` early, and nothing else, for as long as the page is open. A
 * cut that takes one over takes it before this hears the next list: a slot
 * takes its feed in a layout effect.
 */
export function useEarlyFeeds(
  urls: readonly string[],
  token: FeedToken,
): EarlyFeeds {
  const [feeds] = useState(() => new EarlyFeeds());
  const wanted = urls.join('\n');
  useEffect(() => {
    feeds.want(wanted ? wanted.split('\n') : [], token);
  }, [feeds, wanted, token]);
  useEffect(() => () => feeds.close(), [feeds]);
  return feeds;
}
