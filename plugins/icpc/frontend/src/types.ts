import type { ScoreboardPageBody } from '@broccoli/web-sdk/contest';

import type { StandingsEntry, StandingsView } from './contract.gen';

export type {
  Attempt,
  AttemptResult,
  TeamAttempts as AttemptsResponse,
  ContestInfo as IcpcContestInfoResponse,
  NamedProblem,
  ProblemCell,
  ProblemStat,
  StandingsEntry,
} from './contract.gen';

/** A page of the standings, as the server cuts it. */
export type StandingsResponse = StandingsView &
  ScoreboardPageBody<StandingsEntry>;
