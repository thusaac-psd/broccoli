import type { Standing, StandingsResponse } from './types.ts';

/**
 * The shown row under which the points ranking's provisional cut line falls:
 * the last one that would advance if the contest ended now. Null once the
 * advancement is decided, in the other ranking, before the contest, and on a
 * page the line does not cross. A contestant without points never advances,
 * nor a disqualified one, who has no rank.
 */
export function provisionalCutAfter(
  data: Pick<
    StandingsResponse,
    'advancement' | 'advancement_slots' | 'phase' | 'ranking'
  >,
  rows: readonly Pick<Standing, 'user_id' | 'rank' | 'score'>[],
): number | null {
  if (data.advancement || data.ranking !== 'points' || data.phase === 'before')
    return null;
  const advances = (row: Pick<Standing, 'rank' | 'score'>) =>
    row.rank !== null && row.rank <= data.advancement_slots && row.score > 0;
  const held = rows.filter(advances);
  const last = held[held.length - 1];
  if (!last) return null;
  // Every row of the page advances: the line is here only if the last one
  // takes the last place, else it is on a later page or nobody misses out.
  const crossed =
    rows.some((row) => !advances(row)) || last.rank === data.advancement_slots;
  return crossed ? last.user_id : null;
}
