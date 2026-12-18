import { useTranslation } from '@broccoli/web-sdk/i18n';

import { formatClock } from '../clock.ts';
import type { Why } from '../feed/types.ts';

/** What a replay shows, in the story's own words, without the team the
    name bar already names; none for a story with no moment to name. */
function useStoryText(): (why: Why) => string | null {
  const { t } = useTranslation();
  return (why) => {
    switch (why.key) {
      case 'first-solve':
        return t('studio.screen.replay.firstSolve', { problem: why.problem });
      case 'solve-after-misses':
        return t('studio.screen.replay.solveAfterMisses', {
          problem: why.problem,
          misses: why.misses,
        });
      case 'solve':
        return why.misses > 0
          ? t('studio.screen.replay.solveAfterMisses', {
              problem: why.problem,
              misses: why.misses,
            })
          : t('studio.screen.replay.solve', { problem: why.problem });
      case 'new-leader':
        return t('studio.screen.replay.newLeader');
      case 'overtake':
        return why.tied
          ? t('studio.screen.replay.drawsLevel', { place: why.place })
          : t('studio.screen.replay.overtake', { place: why.place });
      case 'top-ten':
        return t('studio.screen.replay.topTen', { place: why.place });
      case 'freeze-soon':
      case 'about-to-pass':
      case 'waiting':
      case 'many-tries':
      case 'working':
        return null;
      default:
        return why satisfies never;
    }
  };
}

/**
 * The strip under a replay's name bar: the moment it replays and when in
 * the contest it was, so a viewer joining mid-clip knows what they see.
 */
export function ReplayStory({
  why,
  elapsedMs,
}: {
  why: Why | null;
  /** The verdict's contest time, when the contest is known. */
  elapsedMs: number | null;
}) {
  const { t } = useTranslation();
  const storyOf = useStoryText();
  const story = why ? storyOf(why) : null;
  if (!story && elapsedMs === null) return null;
  return (
    <div className="replay-story" data-testid="replay-story">
      {story ? <span className="what">{story}</span> : null}
      {elapsedMs !== null ? (
        <span className="when">
          {t('studio.screen.replay.at', { time: formatClock(elapsedMs) })}
        </span>
      ) : null}
    </div>
  );
}
