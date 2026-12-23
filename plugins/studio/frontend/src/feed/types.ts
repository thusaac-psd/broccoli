// The contracts a screen reads: the host's contest, the studio's show, and
// the contest plugin's board and run feeds in their contest-neutral shapes
// (`broccoli_server_sdk::board_feed`, `run_feed`). A screen never reads a
// contest plugin's own JSON.

import type { Reason } from '../suggestions/suggestions.ts';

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

/** One shot of the show: a scene and what it shows. */
export interface Shot {
  scene: string;
  params: Record<string, unknown>;
}

export interface Show {
  version: number;
  program: Shot;
  /** What the director has ready to take: read by staff and the desk. */
  preview?: Shot;
  /** The feeds likely to go on air next, or null: read by an overlay. */
  next?: NextFeeds | null;
  /** What undo puts back on air: read by staff and the desk. */
  previous?: Shot | null;
  held: boolean;
  /** The run the director keeps on the ticker, past its time. */
  pinned_run?: number | null;
  /** Epoch milliseconds of the last move; absent before the first. */
  changed_at_ms?: number | null;
  /** Who made the last move: read by staff only. */
  changed_by?: string | null;
  /** Auto: read by staff only. */
  auto?: Auto;
  /** Epoch milliseconds program last changed. */
  on_air_at_ms?: number | null;
  /** Epoch milliseconds the director last moved by hand. */
  manual_at_ms?: number | null;
  /** The last high story that went on air: what a replay replays. */
  aired?: Aired | null;
  /** The replay on air, while it is. */
  replay?: Replaying | null;
  /** The replay the console may take now: read by staff only. */
  replay_offer?: ReplayOffer | null;
  /** Why none is offered, when none is: read by staff only. */
  replay_unoffered?: Unoffered | null;
}

/** A shot told by the feeds it plays: a team's, or a split's. */
export interface NextFeeds {
  scene: 'team' | 'split';
  teams: number[];
  view?: 'cam' | 'both';
}

/** Why no replay is offered. */
export type Unoffered =
  | 'no-story'
  | 'expired'
  | 'results-held'
  | 'results-unknown'
  | 'not-recorded'
  | 'feed-dropped'
  | 'clip-missing';

/** A high story that went on air. */
export interface Aired {
  team: number;
  /** When the verdict was given, epoch milliseconds on the server's clock. */
  verdict_at_ms: number;
  why: Why;
  /** When it went on air, epoch milliseconds. */
  at_ms: number;
}

/** A replay on air, and what goes back when it ends. */
export interface Replaying {
  /** When it went on air: its name, which an overlay gives back to end it. */
  at_ms: number;
  back: Shot;
}

/** A replay the console may take. */
export interface ReplayOffer {
  team: number;
  verdict_at_ms: number;
  why: Why;
  /** How long until its end is recorded: it may be taken before, and the
      overlay waits. */
  ready_in_ms: number;
  /** When the offer goes, epoch milliseconds. */
  until_ms: number;
}

/** Why Auto took a shot: the reason of the suggestion it took. */
export type Why = Reason;

/** Why Auto stopped. `take` and `undo` are an older show's reasons. */
export type AutoOffReason = 'turned-off' | 'take' | 'undo' | 'lapsed';

/** The last thing Auto did. */
export type AutoNote =
  | { kind: 'cut'; why: Why; at_ms: number }
  | { kind: 'return'; at_ms: number }
  | { kind: 'off'; reason: AutoOffReason; by: string; at_ms: number };

/** Auto: off while it has no driver. The server cuts; consoles only
    turn it on or off and pin the shot on air. */
export interface Auto {
  /** Who turned it on, and when. */
  driver: { by: string; on_at_ms: number } | null;
  /** The director pinned the shot on air. */
  paused: boolean;
  /** The shot it put on air, while that is on air. */
  own: Shot | null;
  last: AutoNote | null;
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

/** Where team feeds play from: `studio`'s `feeds` route. */
export interface FeedSettings {
  /** The relay's WHEP address, or null while no relay is set. */
  relay_url: string | null;
  /** The relay has fetched its config, so it lets a feed through only
      with a feed token. Until then anyone on the network can watch. */
  tokens_enforced: boolean;
  /** Staff let team screens on air while results are hidden. */
  screens_while_held: boolean;
  /** Machines send each feed's small copy, which an on-air slot plays
      while the full feed warms or drops; absent from an older server. */
  small_copies?: boolean;
  /** Whether the contest's results are public now, by its type's rule:
      `unknown` when the type declares none or could not answer. */
  results: 'held' | 'open' | 'unknown';
  /** How the type's rule holds results while the contest runs:
      `until_reveal` from the start, through the end until staff reveal
      them; `late` only for a last stretch (a freeze). */
  hold: 'always' | 'until_end' | 'until_reveal' | 'late' | 'never' | 'unknown';
  /** The contest has started: before it, the run feed is hidden. */
  started: boolean;
  /** The contest has ended. */
  ended: boolean;
}

/** The teams at work on their screens now (`studio`'s `activity` route):
    empty while the contest does not measure screen activity. */
export interface ActivityFeed {
  working: number[];
}

/** How one team feed stands on the relay. */
export interface RelayFeed {
  /** `down`: published once and not now; `never`: not since the relay
      started; `cold`: with on-demand feeds, a full feed its machine holds
      back because nobody may show it soon, its small copy up. */
  state: 'up' | 'down' | 'never' | 'cold';
  readers: number;
  /** Kilobits a second since the relay's last report, while up. */
  kbps: number | null;
}

/** A team and its two feeds. */
export interface RelayTeam {
  user_id: number;
  username: string;
  display_name: string;
  room: string | null;
  seat: string | null;
  cam: RelayFeed;
  screen: RelayFeed;
  /** The small copies the feed wall plays. */
  cam_thumb: RelayFeed;
  screen_thumb: RelayFeed;
}

/** The relay and every team's feeds, for the setup page. */
export interface RelayStatus {
  /** Seconds since the relay last reported; null before it ever has. */
  heard_secs_ago: number | null;
  /** The relay machine's own WHEP addresses, such as http://10.0.0.5:8889. */
  addresses: string[];
  up: number;
  expected: number;
  /** Failures first. */
  teams: RelayTeam[];
}

export interface RunFeed {
  held_back: boolean;
  runs: FeedRun[];
}

/** The MC's crib (`studio`'s `crib` route): what the board does not carry. */
export interface Crib {
  /** Teams that have a pronunciation. */
  teams: { user_id: number; pronunciation: string }[];
  /** Every problem, in the contest's order. */
  problems: {
    problem_id: number;
    label: string;
    /** Absent before the contest starts, unless the reader is staff. */
    title?: string;
    idea: string;
    note: string;
  }[];
  /** The most characters a problem's idea and note hold. */
  limits: { idea: number; note: number };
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

/** What a capture machine said in its last beat. */
export interface MachineReport {
  /** The webcams it found, by name. */
  cameras: string[];
  /** Whether it can capture its screen. */
  screen: boolean;
  /** Its screen is not captured because the desktop runs on Wayland. */
  wayland: boolean;
  cam_running: boolean;
  screen_running: boolean;
  /** Restarts of its capture since the agent started. */
  restarts: number;
  last_error: string | null;
  version: string;
  /** Its ffmpeg has no tee muxer, so it sends no small copies. */
  no_tee: boolean;
  /** The feeds whose lost small copy it gave up bringing back. */
  copy_lost: ('cam' | 'screen')[];
  /** It holds its poll on the relay's order hub (on-demand feeds). */
  hub: boolean;
  /** Why it sends every feed at full rate though on-demand is on. */
  fallback: string | null;
  /** It cannot count how much its screen changes. */
  no_meter: boolean;
  /**
   * How much its screen changes against its own last 10 minutes, 0 to 10;
   * null when it has no value.
   */
  activity: number | null;
  /**
   * Each running feed's frames a second over its last 10 s against the rate
   * it is encoded at, once it has run that long.
   */
  rates: FeedRate[];
  /** The share of its cores busy since its last beat, 0 to 1. */
  cpu_busy: number | null;
}

/** One feed's measured frame rate. */
export interface FeedRate {
  feed: 'cam' | 'screen';
  fps: number;
  /** The rate it is encoded at. */
  want: number;
}

/** A contestant machine enrolled to capture its team. */
export interface CaptureMachine {
  id: number;
  hostname: string;
  /** The team it captures; null while unassigned. */
  user_id: number | null;
  username: string | null;
  display_name: string | null;
  room: string | null;
  seat: string | null;
  /** Staff stopped this machine alone. */
  stopped: boolean;
  /** Null before its first beat. */
  seen_secs_ago: number | null;
  report: MachineReport | null;
  /** It enrolled again under a name already enrolled; staff have not yet
      confirmed it is the machine at that seat. */
  reenrolled: boolean;
}

/** A team a machine can be assigned to. */
export interface CaptureTeam {
  user_id: number;
  username: string;
  display_name: string;
  room: string | null;
  seat: string | null;
}

/** The contest's capture machines (`studio`'s `capture` route). */
export interface Capture {
  /** The enrolment code, while one is live. */
  code: string | null;
  code_expires_in_secs: number | null;
  /** Every machine stops capturing. */
  paused: boolean;
  /** Machines also send the small copies the console's feed wall plays. */
  thumbs: boolean;
  /**
   * Machines count how much each screen changes, off the small copies:
   * only while `thumbs` is on too.
   */
  activity: boolean;
  /** Full feeds go only while they may be shown soon (on-demand feeds). */
  on_demand: boolean;
  /** The contest has started, so a live code should be revoked. */
  started: boolean;
  /** Many wrong enrolment codes came in the last minute. */
  guessing: boolean;
  /** Unassigned first. */
  agents: CaptureMachine[];
  teams: CaptureTeam[];
}

/** What assigning machines from the seat plan did. */
export interface SeatsApplied {
  assigned: number;
  /** Machines the seat plan names that have not enrolled. */
  unknown_hosts: string[];
}

/** Which feeds the relay records. */
/** What is recorded: `replays` keeps the last 10 minutes of webcams for the
    broadcast's replays; the others keep what they name for the days set. */
export type RecordingMode = 'off' | 'replays' | 'webcams' | 'screens' | 'both';

/** The modes that keep recordings for days. */
export type FullRecordingMode = 'webcams' | 'screens' | 'both';

/** The relay's disk, as it last reported it. */
export interface RelayDisk {
  free_bytes: number;
  total_bytes: number;
  /** What the recordings take now. */
  recorded_bytes: number;
}

/** How the danmaku agent stands, as it last told the inbox. */
export interface DanmakuAgent {
  connected: boolean;
  room_id?: number | null;
  /** The streamer's name, as Bilibili gives it. */
  anchor?: string | null;
  /** Why it is not connected, in words for the director. */
  error?: string | null;
}

/** One viewer's danmaku the inbox took. */
export interface DanmakuMessage {
  msg_id: string;
  uname: string;
  text: string;
  received_at_ms: number;
}

/** Bilibili danmaku for the contest (`studio`'s `danmaku` route). */
export interface Danmaku {
  enabled: boolean;
  has_token: boolean;
  agent: DanmakuAgent | null;
  /** On, and the agent has not posted for 30 seconds. */
  lost: boolean;
  seen_at_ms: number | null;
  /** Newest first. */
  messages: DanmakuMessage[];
}

/** Recording, for the setup page (`studio`'s `recording` route). */
export interface Recording {
  mode: RecordingMode;
  /** Staff saved a choice; until then `mode` is the default: replays once
      a relay is set, else off. */
  chosen: boolean;
  retention_days: number;
  /** From half an hour before the start to half an hour after the close. */
  window_start_ms: number;
  window_end_ms: number;
  in_window: boolean;
  recording_webcams: boolean;
  recording_screens: boolean;
  /** The setting records, in the window, but the relay's disk is full. */
  stopped_for_space: boolean;
  /** Machines assigned a team and not stopped. */
  machines: number;
  /** Those machines also count how much each screen changes. */
  activity: boolean;
  /** What each mode takes over the window, in bytes; replays at any one
      time, since they keep only the last minutes. */
  estimates: {
    replays: number;
    webcams: number;
    screens: number;
    both: number;
  };
  disk: RelayDisk | null;
  relay_heard_secs_ago: number | null;
  /** When the newest recordings are due for deletion. */
  due_ms: number | null;
  /** Past due, with the relay that deletes them silent. */
  overdue: boolean;
  delete_pending: boolean;
  deleted_ms: number | null;
  deleted_by: string | null;
  now_ms: number;
  /** Who opened which team's recordings, newest first. */
  playbacks: Playback[];
}

/** One opening of a team's recordings, as staff see it logged. */
export interface Playback {
  user_id: number;
  /** Null once the team's account is gone. */
  username: string | null;
  display_name: string | null;
  viewer: string;
  at_ms: number;
}

/** What opens one team's recordings on the relay. */
export interface PlaybackGrant {
  token: string;
  expires_in_secs: number;
  /** The relay's playback server, such as `http://10.0.0.5:9996`. */
  base: string;
  cam: string;
  screen: string;
}

/** What contestants are told of capture and recording. */
export interface RecordingNotice {
  capture: boolean;
  mode: RecordingMode;
  retention_days: number;
  /** The machines also count how much each screen changes. */
  activity: boolean;
}
