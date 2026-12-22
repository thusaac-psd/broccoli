import type { MatchView } from './contract.gen';

export type {
  BracketView as BracketResponse,
  GameView,
  MatchKind,
  PhaseName as MatchPhase,
  MatchView,
  OrderRequest,
  SetupRequest,
  SetupView as SetupResponse,
  StageView,
} from './contract.gen';

/**
 * A problem group or order of a match: a problem the viewer may not see is
 * `null` and keeps its position.
 */
export type MaskedGroup = MatchView['group_a'];
