import type { Board as SharedBoard, Mine } from './contract.gen';

export type {
  Balloon,
  ColorEntry,
  FetchReason,
  Item,
  Line,
  LineView,
  Mine,
  Outcome,
  Page,
  Problem,
  QueueSort,
  Team,
  TeamCard,
  TeamView,
} from './contract.gen';
export type { SharedBoard };

/** What every view of the page needs: the shared board with the caller's own. */
export interface Board extends SharedBoard {
  pickup: Mine['pickup'];
  me: number;
}

/** The moves a runner makes, each the last part of its route. */
export type Move = 'claim' | 'release' | 'deliver' | 'undeliver' | 'retrieved';
