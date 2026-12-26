// The contracts a screen reads: the studio's own, written from its Rust types
// (`contract.gen.ts`), the host's contest, and the contest plugin's board and
// run feeds in their contest-neutral shapes
// (`broccoli_server_sdk::board_feed`, `run_feed`). A screen never reads a
// contest plugin's own JSON.

export type {
  ActivityFeed,
  Aired,
  Auto,
  Note as AutoNote,
  OffReason as AutoOffReason,
  CaptureView as Capture,
  AgentView as CaptureMachine,
  TeamChoice as CaptureTeam,
  Crib,
  Danmaku,
  DanmakuAgent,
  DanmakuMessage,
  FeedRate,
  FeedSettings,
  AgentReport as MachineReport,
  NextFeeds,
  Playback,
  PlaybackGrant,
  Presets,
  RecordingView as Recording,
  RecordingMode,
  RecordingNotice,
  DiskReport as RelayDisk,
  FeedStatus as RelayFeed,
  RelayStatus,
  TeamFeedStatus as RelayTeam,
  ReplayOffer,
  SeatsApplied,
  Shot,
  Show,
  Unoffered,
  Reason as Why,
} from '../contract.gen.ts';

/** The contest as `spectateContest` answers it, the fields a screen uses. */
export interface ScreenContest {
  id: number;
  title: string;
  contest_type: string;
  start_time: string;
  end_time: string;
  phase: 'before' | 'during' | 'after' | string;
  timeline: {
    ends_at: string;
    paused_since?: string | null;
  };
}

export type CellStatus =
  | 'untried'
  | 'solved'
  | 'partial'
  | 'rejected'
  | 'pending';

export interface BoardCell {
  status: CellStatus;
  first_solve?: boolean;
  rejected?: number;
  pending?: number;
  solved_minute?: number;
  score?: number;
}

export interface BoardRow {
  rank?: number;
  user_id: number;
  username: string;
  display_name: string;
  members?: string[];
  organization?: string;
  short_name?: string;
  /** Content hashes the host serves at `/contests/{id}/team-images/{hash}`. */
  logo_hash?: string;
  photo_hash?: string;
  solved?: number;
  penalty_minutes?: number;
  score?: number;
  disqualified?: boolean;
  cells: BoardCell[];
  /**
   * Where the row stands as revealed so far, while its `rank` is not final:
   * a ceremony's rows carry it. A live board's rows never do.
   */
  position?: number;
}

export interface BoardFeed {
  held_back: boolean;
  holds_from_seconds?: number;
  full: boolean;
  /** The board shows no problem's result: every cell reads untried,
      whatever its team did. Left out when it shows them. */
  problem_results_hidden?: boolean;
  problems: { id: number; label: string; max_score?: number }[];
  rows: BoardRow[];
}

export interface FeedRun {
  id: number;
  user_id: number;
  username: string;
  display_name: string;
  problem_id: number;
  label: string;
  contest_seconds: number;
  status: 'pending' | 'judged';
  accepted?: boolean;
  verdict?: string;
  score?: number;
  first_solve?: boolean;
  disqualified?: boolean;
  /** When it was submitted, server time in epoch milliseconds. */
  submitted_at_ms: number;
  /** When its result landed; absent while it is pending or held back. */
  judged_at_ms?: number;
}

export interface RunFeed {
  held_back: boolean;
  runs: FeedRun[];
}

/** An award a final place earns, as the contest plugin names it. */
export interface Award {
  id: string;
  /** 1 is the highest. */
  tier: number;
  /** The plugin's key for the award's name, in the viewer's language. */
  label_key: string;
}

/** A row of the ceremony: the board's row, `rank` set once its place is final. */
export interface CeremonyRow extends BoardRow {
  award?: Award;
}

export type CeremonyMoment = 'armed' | 'revealed' | 'placed' | 'awarded';

/**
 * The awards ceremony as revealed so far (`broccoli_server_sdk::ceremony_feed`),
 * from the presenter's last press and nothing later.
 */
export interface CeremonyFeed {
  started: boolean;
  ended: boolean;
  problems: BoardFeed['problems'];
  rows: CeremonyRow[];
  focus?: {
    user_id: number;
    moment: CeremonyMoment;
    /** Index into `problems`. */
    problem?: number;
  };
}

/** The modes that keep recordings for days. */
export type FullRecordingMode = 'webcams' | 'screens' | 'both';
