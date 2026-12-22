import type { ScoreboardPageBody } from '@broccoli/web-sdk/contest';

import type { Standing, StandingsView } from './contract.gen';

export type {
  ContestInfo as ContestInfoResponse,
  CreditStatus,
  ProblemCell,
  ProblemSlots,
  QualificationVerdict,
  Ranking,
  Standing,
} from './contract.gen';

/** A page of the standings, as the server cuts it. */
export type StandingsResponse = StandingsView & ScoreboardPageBody<Standing>;
