import type { ScoreboardPageBody } from '@broccoli/web-sdk/contest';

import type { RankEntry, ScoreboardView } from './contract.gen';

export type {
  ContestInfo as ContestInfoResponse,
  FeedbackLevel,
  ProblemScore,
  RankEntry as ScoreboardEntry,
  ScoreboardTiebreaker,
  ScoreboardVisibility,
  ScoringMode,
  SubtaskInfo,
  SubtaskScoreDetail as SubtaskScoreEntry,
  SubtaskScores as SubtaskScoresResponse,
  SubtaskScoringMethod,
  TaskInfo as TaskConfigResponse,
  TokenMode,
  TokenStatus as TokenStatusResponse,
} from './contract.gen';

/** A page of the scoreboard, as the server cuts it. */
export type ScoreboardResponse = ScoreboardView & ScoreboardPageBody<RankEntry>;
