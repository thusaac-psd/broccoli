// Written from the plugin's Rust types: change those, then run its tests with
// WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.

/** What the plugin holds its callers to. */
export const LIMITS = {
  BLOCKS_MAX: 40,
  SIDE_MIN: 8,
  SLATE_NAME_MAX: 80,
  SLATE_TEXT_MAX: 500,
  SLATE_URL_MAX: 500,
  SPONSORS_MAX: 24,
  PRESET_LINE_MAX: 80,
  NOTICE_MAX: 200,
  RELAY_URL_MAX: 300,
  RELAY_QUIET_SECS: 10,
  MACHINE_SILENT_SECS: 30,
  CAPTURE_AFTER_END_MINUTES: 30,
  RETENTION_MAX_DAYS: 365,
  REPLAY_KEEP_MINUTES: 10,
  REPLAY_BEFORE_MS: 3000,
  REPLAY_AFTER_MS: 7000,
  REPLAY_READY_MS: 8000,
  REPLAY_SLACK_MS: 15000,
  SUGGESTIONS_SERVED: 5,
  SUGGESTIONS_STALE_MS: 6000,
  MANUAL_QUIET_MS: 20000,
  SCREEN_NAME_MAX: 40,
  SCREENS_WAITING_MAX: 30,
} as const;

/**
 * The teams at work on their screens now, by id.
 */
export type ActivityFeed = {
  working: Array<number>;
};

/**
 * What an agent says of itself in each beat, kept as it was last said.
 */
export type AgentReport = {
  /**
   * The webcams it found, by name.
   */
  cameras: Array<string>;
  /**
   * Whether it can capture the screen.
   */
  screen: boolean;
  /**
   * The screen is not captured because the desktop runs on Wayland.
   */
  wayland: boolean;
  /**
   * Whether each feed goes out now: its encoder runs and has sent a
   * frame.
   */
  cam_running: boolean;
  screen_running: boolean;
  /**
   * How many times an encoder was started again since the agent started.
   */
  restarts: number;
  /**
   * Its last error, in one line.
   */
  last_error: string | null;
  /**
   * The agent's release.
   */
  version: string;
  /**
   * Its ffmpeg has no tee muxer, so it sends no small copies.
   */
  no_tee: boolean;
  /**
   * The feeds, `cam` or `screen`, whose lost small copy it gave up
   * bringing back: restarting the feed did not.
   */
  copy_lost: ('cam' | 'screen')[];
  /**
   * It cannot measure screen activity: its ffmpeg lacks the meter's
   * filters, or the meter kept its screen feed from starting.
   */
  no_meter: boolean;
  /**
   * How much the screen changes against its own last 10 minutes, from 0
   * to [`ACTIVITY_MAX`]; none when the agent has no value. Only the
   * latest is kept.
   */
  activity: number | null;
  /**
   * It holds its long poll on the relay's order hub, so it follows
   * on-demand feeds.
   */
  hub: boolean;
  /**
   * Why it sends every feed at full rate though on-demand is on, in one
   * line: the hub cannot be reached, or its platform does not follow
   * on-demand.
   */
  fallback: string | null;
  /**
   * Each running feed's measured frames a second against its encoded
   * rate: under it, ffmpeg cannot keep up, as when the CPU is busy.
   */
  rates: Array<FeedRate>;
  /**
   * The share of the machine's cores busy since its last beat, 0 to 1.
   */
  cpu_busy: number | null;
  /**
   * How many seconds back the webcam it keeps in memory for replays
   * reaches without a break; none while it keeps none.
   */
  replay_secs: number | null;
  /**
   * The name the machine goes by now, whatever name it enrolled under.
   */
  hostname: string;
};

/**
 * A machine as the setup page lists it.
 */
export type AgentView = {
  id: number;
  hostname: string;
  user_id: number | null;
  username: string | null;
  display_name: string | null;
  room: string | null;
  seat: string | null;
  stopped: boolean;
  /**
   * Seconds since it last beat; none before its first beat.
   */
  seen_secs_ago: number | null;
  report: AgentReport | null;
  /**
   * It enrolled again under a name already enrolled, and staff have not
   * yet confirmed it is the machine at that seat.
   */
  reenrolled: boolean;
  /**
   * It counts as enrolled again because its beats now come from another
   * machine, or from one renamed: a lab image copied after it enrolled
   * makes many machines share one enrolment.
   */
  identity_changed: boolean;
  /**
   * The team the seat plan seats at this machine, when it is not the
   * machine's own: the feed carries another team's name. Staff may have
   * assigned by hand, so nothing follows the plan until they apply it.
   */
  plan_team: string | null;
  /**
   * The machine the seat plan puts this machine's team at, when it is
   * another one.
   */
  plan_machine: string | null;
};

/**
 * A high story that went on air: what a replay replays.
 */
export type Aired = {
  team: number;
  /**
   * When the verdict that made the story was given, epoch milliseconds
   * on the server's clock.
   */
  verdict_at_ms: number;
  why: Reason;
  /**
   * When it went on air, epoch milliseconds.
   */
  at_ms: number;
};

/**
 * What staff set on one machine.
 */
export type Assignment = {
  /**
   * The team it captures for; none to take its team away.
   */
  user_id: number | null;
  /**
   * Whether it is stopped.
   */
  stopped: boolean;
};

/**
 * Auto, without what only the server's next cut needs.
 */
export type Auto = {
  /**
   * Who turned it on, and when; null while it is off.
   */
  driver: Driver | null;
  /**
   * The director pinned the shot on air.
   */
  paused: boolean;
  /**
   * The shot it put on air, while that is on air.
   */
  own: Shot | null;
  /**
   * The last thing it did.
   */
  last: Note | null;
};

export type AutoPauseRequest = {
  version: number;
  paused: boolean;
};

/**
 * What fills the frame behind the blocks.
 */
export type Background = {
  source: BackgroundSource;
  /**
   * A picture's hash, for `source: asset`.
   */
  asset?: string;
  fit: Fit;
};

export type BackgroundSource = "theme" | "kit" | "asset";

/**
 * One block on the canvas.
 */
export type Block = {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
  locked?: boolean;
  hidden?: boolean;
  kind: string;
  /**
   * What the block draws; checked against `kind`.
   */
  props: Record<string, unknown>;
};

/**
 * The switches of capture to change; one left out stays as it is.
 */
export type CaptureSwitch = {
  paused?: boolean;
  /**
   * Keep capturing after the contest is over.
   */
  after_end?: boolean;
  thumbs?: boolean;
  activity?: boolean;
  on_demand?: boolean;
  /**
   * Turn on-demand feeds even though the contest has started, knowing
   * every feed blinks once.
   */
  confirm?: boolean;
};

/**
 * Capture for one contest, as the setup page shows it.
 */
export type CaptureView = {
  /**
   * The enrolment code; none when there is none or it expired.
   */
  code: string | null;
  code_expires_in_secs: number | null;
  paused: boolean;
  /**
   * Machines keep capturing after the contest is over.
   */
  after_end: boolean;
  /**
   * The contest is over and machines do not keep capturing, so every
   * machine sends nothing.
   */
  over: boolean;
  /**
   * Machines send the small copies the feed wall plays.
   */
  thumbs: boolean;
  /**
   * Machines measure screen activity on the screen's small copy.
   */
  activity: boolean;
  /**
   * Machines send a feed at full rate only while it is recorded or may
   * be shown soon (`warm`).
   */
  on_demand: boolean;
  /**
   * The contest has started: a code still live lets anyone holding it
   * enrol, so the page says to revoke it.
   */
  started: boolean;
  /**
   * [`FAILURES_MAX`] wrong enrolment codes came in the last
   * [`FAILURE_WINDOW_SECS`], from any contest: someone may be guessing.
   */
  guessing: boolean;
  /**
   * Every machine: unassigned first, then by hostname.
   */
  agents: Array<AgentView>;
  /**
   * Every team; the page orders them by room and seat as people read them.
   */
  teams: Array<TeamChoice>;
};

export type ClearedScreens = {
  /**
   * How many waiting screens were forgotten.
   */
  cleared: number;
};

/**
 * The re-enrolled machines staff confirm at once, by id.
 */
export type ConfirmedMachines = {
  agents: number[];
};

export type CreateSlate = {
  name: string;
  /**
   * Absent for an empty slate; a duplicate or an import sends one.
   */
  slate?: Slate;
};

export type Crib = {
  /**
   * Teams that have a pronunciation, by user id.
   */
  teams: Array<TeamCrib>;
  /**
   * Every problem of the contest, in its order.
   */
  problems: Array<ProblemCrib>;
  limits: NoteLimits;
};

/**
 * Danmaku for a contest, as setup and the console read it.
 */
export type Danmaku = {
  enabled: boolean;
  /**
   * An inbox token was issued.
   */
  has_token: boolean;
  /**
   * How the agent stands, as it last said; none before it first posts.
   */
  agent: DanmakuAgent | null;
  /**
   * The agent has not posted for [`LOST_AFTER_MS`] while on.
   */
  lost: boolean;
  /**
   * Epoch milliseconds the agent last posted.
   */
  seen_at_ms: number | null;
  messages: Array<DanmakuMessage>;
};

/**
 * How the agent stands, as it last said.
 */
export type DanmakuAgent = {
  connected: boolean;
  room_id: number | null;
  anchor: string | null;
  error: string | null;
};

/**
 * A stored danmaku as the console lists it.
 */
export type DanmakuMessage = {
  msg_id: string;
  uname: string;
  text: string;
  /**
   * Epoch milliseconds the inbox took it.
   */
  received_at_ms: number;
};

export type DanmakuPick = {
  /**
   * The show version the console read.
   */
  version: number;
  msg_id: string;
};

export type DanmakuSwitch = {
  enabled: boolean;
};

/**
 * A new inbox token, shown once.
 */
export type DanmakuToken = {
  token: string;
};

/**
 * One problem's notes for the desk, as sent and as saved.
 */
export type DeskNote = {
  idea: string;
  note: string;
};

/**
 * The relay's disk, as it last reported it.
 */
export type DiskReport = {
  /**
   * Free bytes on the recordings' filesystem.
   */
  free_bytes: number;
  /**
   * That filesystem's size.
   */
  total_bytes: number;
  /**
   * What the recordings take now.
   */
  recorded_bytes: number;
};

/**
 * The answer of a route with nothing to say but that it was done.
 */
export type Done = Record<symbol, never>;

/**
 * Who turned Auto on, and when.
 */
export type Driver = {
  by: string;
  /**
   * Epoch milliseconds. A show stored while a console drove Auto keeps
   * that console's last beat here.
   */
  on_at_ms: number;
};

/**
 * What each mode takes over the window.
 */
export type Estimates = {
  /**
   * Steady, not over the window: the last minutes only.
   */
  replays: number;
  webcams: number;
  screens: number;
  both: number;
};

/**
 * One logged move, as the log export writes it: its time as UTC text.
 */
export type ExportedMove = {
  action: string;
  shot: Shot | null;
  held: boolean;
  /**
   * UTC, to the millisecond.
   */
  at: string;
  by: string;
  note: Note | null;
};

/**
 * One playback, as the log export writes it: its time as UTC text.
 */
export type ExportedPlayback = {
  user_id: number;
  username: string | null;
  display_name: string | null;
  viewer: string;
  /**
   * UTC, to the millisecond.
   */
  at: string;
};

/**
 * One feed's measured rate, as an agent reports it.
 */
export type FeedRate = {
  /**
   * `cam` or `screen`.
   */
  feed: 'cam' | 'screen';
  fps: number;
  /**
   * The rate it is encoded at.
   */
  want: number;
};

/**
 * The scenes that play teams' live feeds.
 */
export type FeedScene = "team" | "split";

/**
 * Where team feeds play from, and whether screens may go on air.
 */
export type FeedSettings = {
  /**
   * Whether the contest's results are public now, by its type's rule:
   * `unknown` when the type declares none or could not answer.
   */
  results: 'held' | 'open' | 'unknown';
  hold: Hold;
  /**
   * The contest has started: before it, the run feed is hidden.
   */
  started: boolean;
  ended: boolean;
  relay_url: string | null;
  tokens_enforced: boolean;
  /**
   * Team screens may go on air while results are hidden. Off unless
   * staff turned it on: a screen can show its team's own verdicts.
   */
  screens_while_held: boolean;
  /**
   * Machines send each feed's small copy, so an on-air slot can play
   * it while the full feed warms or drops; off, it asks for none.
   */
  small_copies: boolean;
};

/**
 * How one team feed stands.
 */
export type FeedState = "down" | "never" | "cold" | "up";

/**
 * One team feed, as the setup page shows it.
 */
export type FeedStatus = {
  state: FeedState;
  readers: number;
  /**
   * Kilobits a second since the relay's last report.
   */
  kbps: number | null;
};

/**
 * A token for watching team feeds on the relay.
 */
export type FeedToken = {
  token: string;
  /**
   * It opens teams' screens too, not only their webcams.
   */
  screens: boolean;
  expires_in_secs: number;
};

/**
 * Which of a team's feeds a shot asks for, where it asks: its webcam
 * alone, or its webcam over its screen.
 */
export type FeedView = "cam" | "both";

/**
 * A contest's feed settings, as the overlays and the setup page read them.
 */
export type FeedsRequest = {
  /**
   * The relay's WHEP address, such as `http://10.0.0.5:8889`, with no
   * trailing slash; `None` while no relay is set.
   */
  relay_url: string | null;
};

export type Fit = "cover" | "contain";

/**
 * The floor as a broadcast reader reads it.
 */
export type Floor = {
  places: Array<Place>;
};

export type ForgottenScreen = {
  /**
   * The key made for the screen, for the Screens page to revoke.
   */
  key_id: number | null;
};

/**
 * What a venue screen shows: its name and item once paired, else a code.
 */
export type Hello = {
  /**
   * The screen's secret, which it keeps and sends with each ask.
   */
  token: string;
  id: number;
  name: string | null;
  code: string | null;
  showing: VenueItem | null;
  /**
   * The screen's display key, given once: at the first ask after pairing.
   */
  key: string | null;
  /**
   * How long the screen shows its name large for, from now.
   */
  identify_ms: number;
  /**
   * The contest's title, once the screen is paired: an unpaired screen
   * is anyone's, so it learns nothing of the contest.
   */
  contest_title: string | null;
};

export type HelloRequest = {
  contest_id: number;
  /**
   * The secret the screen was given before; null when it has none.
   */
  token: string | null;
  report: ScreenReport;
};

/**
 * How a contest type's rule holds results while the contest runs.
 */
export type Hold = "always" | "until_end" | "until_reveal" | "late" | "never" | "unknown";

export type HoldRequest = {
  /**
   * The show version the console read. The hold is made whatever moves
   * came since.
   */
  version: number;
  held: boolean;
};

/**
 * A brand kit as stored and drawn. Every slot may be empty: a slate
 * binding to an empty slot draws nothing there.
 */
export type Kit = {
  logo?: string;
  wordmark?: string;
  background?: string;
  /**
   * In the order the sponsors block draws them.
   */
  sponsors: Array<Sponsor>;
  /**
   * `#rrggbb`, for the accent colour role.
   */
  accent?: string;
  /**
   * `#rrggbb`, for the secondary colour role.
   */
  secondary?: string;
  tone: Tone;
};

/**
 * A relay that no longer runs for its contest and still held recordings
 * when it last reported.
 */
export type LeftRelay = {
  instance: string;
  /**
   * The machine's name, or its address.
   */
  name: string;
  recorded_bytes: number;
  /**
   * When it last reported, in epoch milliseconds.
   */
  reported_ms: number;
};

/**
 * The newest moves on the show, newest first.
 */
export type Log = {
  entries: Array<LogEntry>;
};

/**
 * One logged move.
 */
export type LogEntry = {
  id: number;
  version: number;
  action: string;
  shot: Shot | null;
  held: boolean;
  /**
   * Epoch milliseconds.
   */
  at_ms: number;
  by: string;
  /**
   * Auto's reason for its move, or why it stopped.
   */
  note: Note | null;
};

/**
 * The whole log, each list oldest first.
 */
export type LogExport = {
  moves: Array<ExportedMove>;
  playbacks: Array<ExportedPlayback>;
  suggestions: Array<LoggedSuggestion>;
  /**
   * A list stopped at the most one export carries.
   */
  truncated: boolean;
};

/**
 * One logged suggestion: `shown` when it first appeared, `expired` or
 * `dropped` when it went, at UTC text `at`.
 */
export type LoggedSuggestion = {
  action: string;
  id: string;
  shot: unknown;
  reason: unknown;
  stakes: string;
  engine: string;
  at: string;
};

/**
 * The answer to what a console looks at.
 */
export type Looking = {
  on: false;
} | {
  on: true;
  /**
   * How often the console says again what it still looks at.
   */
  repeat_secs: number;
  /**
   * The teams whose feeds are warm, and why.
   */
  warm: Array<WarmTeam>;
};

export type LookingRequest = {
  hovered: number | null;
  selected: number | null;
};

/**
 * A lower third: who is on camera.
 */
export type LowerThird = {
  name: string;
  role: string;
};

/**
 * A shot told by the feeds it plays and nothing else of it: enough for an
 * overlay to connect to them early, and no word the director typed.
 */
export type NextFeeds = {
  scene: FeedScene;
  teams: Array<number>;
  view?: FeedView;
};

/**
 * The last thing Auto did, which every console shows.
 */
export type Note = {
  "kind": "cut";
  why: Reason;
  at_ms: number;
} | {
  "kind": "return";
  at_ms: number;
} | {
  "kind": "off";
  reason: OffReason;
  by: string;
  at_ms: number;
};

/**
 * How long a note's fields may be, served so the editor holds to them.
 */
export type NoteLimits = {
  idea: number;
  note: number;
};

/**
 * Why Auto stopped.
 */
export type OffReason = "turned-off" | "take" | "undo" | "lapsed";

export type PairScreen = {
  /**
   * The code the screen shows.
   */
  code: string;
  name: string;
  group: string;
  /**
   * The display key the Screens page made for the screen, and its id.
   */
  key: string;
  key_id: number;
};

export type PinRequest = {
  version: number;
  /**
   * The run to keep on the ticker; null lets the pinned one go.
   */
  run: number | null;
};

/**
 * One team's place on the floor; a field the contest has not set is left
 * out.
 */
export type Place = {
  user_id: number;
  room?: string;
  seat?: string;
  /**
   * The first, by name, of the machines enrolled for the team.
   */
  hostname?: string;
};

/**
 * One playback token issued: who opened which team's recordings, when.
 */
export type Playback = {
  user_id: number;
  username: string | null;
  display_name: string | null;
  viewer: string;
  at_ms: number;
};

/**
 * What opens one team's recordings on the relay.
 */
export type PlaybackGrant = {
  token: string;
  expires_in_secs: number;
  /**
   * The relay's playback server, such as `http://10.0.0.5:9996`.
   */
  base: string;
  /**
   * The path of the team's webcam on it.
   */
  cam: string;
  /**
   * The path of the team's screen on it.
   */
  screen: string;
};

/**
 * The presets at a version, which grows by one with every save: what a
 * console reads, and what it sends back to save over that version.
 */
export type Presets = {
  /**
   * 0 while the contest never saved any.
   */
  version: number;
  lower_thirds: Array<LowerThird>;
  notices: Array<string>;
};

export type PreviewRequest = {
  version: number;
  shot: Shot;
};

export type ProblemCrib = {
  problem_id: number;
  label: string;
  /**
   * Absent until the contest starts, for a reader who is not staff: a
   * title can give a problem away before its statement is out.
   */
  title?: string;
  idea: string;
  note: string;
};

/**
 * Why a story is worth a cut, as a message key and its values: the
 * console, the tablet and the log each render it in their own language.
 */
export type Reason = {
  "key": "first-solve";
  team: number;
  problem: string;
} | {
  "key": "new-leader";
  team: number;
} | {
  "key": "overtake";
  team: number;
  place: number;
  from: number;
  tied: boolean;
} | {
  "key": "solve-after-misses";
  team: number;
  problem: string;
  misses: number;
} | {
  "key": "top-ten";
  team: number;
  place: number;
} | {
  "key": "solve";
  team: number;
  problem: string;
  misses: number;
} | {
  "key": "freeze-soon";
  minutes: number;
} | {
  "key": "about-to-pass";
  team: number;
  problem: string;
  passes: number;
} | {
  "key": "waiting";
  team: number;
  problem: string;
} | {
  "key": "many-tries";
  team: number;
  problem: string;
  tries: number;
} | {
  "key": "working";
  team: number;
  problem: string;
};

/**
 * Which feeds are recorded: `Replays` keeps only the last
 * [`REPLAY_KEEP_MINUTES`] of webcams, for the broadcast's replays; the
 * others keep what they name for the retention's days.
 */
export type RecordingMode = "off" | "replays" | "webcams" | "screens" | "both";

/**
 * What a contestant is told: whether their contest captures machines and
 * what it records, and for how long it keeps it.
 */
export type RecordingNotice = {
  capture: boolean;
  mode: RecordingMode;
  retention_days: number;
  /**
   * The machines also count how much each screen changes: the contest
   * captures, measures screen activity, and sends the small copies the
   * meter reads.
   */
  activity: boolean;
};

/**
 * The setting staff save.
 */
export type RecordingSetting = {
  mode: RecordingMode;
  retention_days: number;
};

/**
 * Recording as the setup page shows it.
 */
export type RecordingView = {
  mode: RecordingMode;
  /**
   * Staff chose the mode; until then it is the default.
   */
  chosen: boolean;
  retention_days: number;
  /**
   * How long the relay keeps a recorded file now, in minutes: a setting
   * that keeps less deletes older footage at once.
   */
  keep_minutes: number;
  /**
   * The window, in epoch milliseconds.
   */
  window_start_ms: number;
  window_end_ms: number;
  in_window: boolean;
  /**
   * What the relay records now, by the rules it is answered with.
   */
  recording_webcams: boolean;
  recording_screens: boolean;
  /**
   * The setting records, in the window, but the disk is too full.
   */
  stopped_for_space: boolean;
  /**
   * Machines assigned a team and not stopped.
   */
  machines: number;
  /**
   * Those machines also count how much each screen changes, so the
   * notice says so ([`Notice::activity`]).
   */
  activity: boolean;
  /**
   * What the window takes on disk under each mode, for those machines.
   */
  estimates: Estimates;
  /**
   * The relay's disk as last reported; none before a relay reported.
   */
  disk: DiskReport | null;
  /**
   * Seconds since the relay last reported.
   */
  relay_heard_secs_ago: number | null;
  /**
   * When the last recorded files are due for deletion, in epoch
   * milliseconds.
   */
  due_ms: number | null;
  /**
   * Files are past due and the relay, which deletes them, is silent.
   */
  overdue: boolean;
  delete_pending: boolean;
  /**
   * Relays no longer in use that still held recordings when they last
   * reported.
   */
  left_on: Array<LeftRelay>;
  deleted_ms: number | null;
  deleted_by: string | null;
  /**
   * The database clock's now, in epoch milliseconds, for the page.
   */
  now_ms: number;
  /**
   * Who opened which team's recordings, newest first.
   */
  playbacks: Array<Playback>;
};

/**
 * The relay as the setup page shows it.
 */
export type RelayStatus = {
  /**
   * Seconds since the relay last reported; `None` before its first.
   */
  heard_secs_ago: number | null;
  /**
   * The WHEP addresses the relay machine reported for itself.
   */
  addresses: Array<string>;
  /**
   * Feeds up, out of a webcam and a screen for each team.
   */
  up: number;
  expected: number;
  /**
   * Every team, the ones with a feed down first, then those never seen,
   * then by room, seat and username.
   */
  teams: Array<TeamFeedStatus>;
};

export type ReplayEndRequest = {
  /**
   * When the replay went on air: its name in the show (`replay.at_ms`).
   */
  at_ms: number;
  /**
   * The overlay could not play it.
   */
  unavailable?: boolean;
};

export type ReplayEnded = {
  /**
   * This report ended it; false when it had already ended.
   */
  ended: boolean;
};

/**
 * What opens the replay on air, or in preview, on the relay.
 */
export type ReplayGrant = {
  token: string;
  expires_in_secs: number;
  /**
   * The clip the team's own machine sent the relay, when the relay's
   * recording does not hold it.
   */
  clip: string | null;
  /**
   * Where the clip starts in the relay's recording, epoch milliseconds
   * on the relay's clock; null before the relay reported.
   */
  recorded_from_ms: number | null;
  /**
   * The relay's playback server.
   */
  base: string;
  /**
   * The path of the team's webcam on it.
   */
  path: string;
};

/**
 * A replay the console may take now.
 */
export type ReplayOffer = {
  team: number;
  verdict_at_ms: number;
  why: Reason;
  /**
   * How long until the replay's end is recorded: it may be taken before,
   * and the overlay waits.
   */
  ready_in_ms: number;
  /**
   * When the offer goes, epoch milliseconds.
   */
  until_ms: number;
};

/**
 * A replay on air.
 */
export type ReplayOnAir = {
  /**
   * When it went on air: its name, which an overlay gives back to end it.
   */
  at_ms: number;
  /**
   * What goes back on air when it ends.
   */
  back: Shot;
};

export type SaveKit = {
  /**
   * The version the editor read: 0 for a kit never saved.
   */
  version: number;
  kit: Kit;
};

export type SaveSlate = {
  /**
   * The version the editor read.
   */
  version: number;
  name: string;
  slate: Slate;
};

export type SaveVenue = {
  /**
   * The version the Screens page read: 0 before the first save.
   */
  version: number;
  plan: VenuePlan;
};

/**
 * The screen a route changed.
 */
export type ScreenId = {
  id: number;
};

/**
 * What a screen says of itself each time it asks.
 */
export type ScreenReport = {
  /**
   * Its size in CSS pixels.
   */
  width: number;
  height: number;
  /**
   * Whether it hears changes as they happen; false while it asks again
   * every few seconds instead.
   */
  live: boolean;
  /**
   * What it draws now, as a short name: `program`, a scene, `slate`,
   * `holding` while it has nothing to draw.
   */
  showing: string;
  /**
   * Why it falls short, when it does: `no-key`, `offline`.
   */
  fault: string | null;
};

export type ScreensWhileHeld = {
  on: boolean;
};

/**
 * What assigning machines from the seat plan did, and capture after it.
 */
export type SeatsAnswer = {
  applied: SeatsApplied;
  capture: CaptureView;
};

/**
 * What assigning machines from the seat plan did.
 */
export type SeatsApplied = {
  /**
   * Machines now capturing for the team the seat plan seats at them.
   */
  assigned: number;
  /**
   * Machines the seat plan names that have not enrolled, as it spells
   * them.
   */
  unknown_hosts: Array<string>;
};

/**
 * The list as readers get it: empty and `stale` once no post came for
 * [`STALE_MS`], or before the first.
 */
export type Served = {
  version: number;
  stale: boolean;
  /**
   * Milliseconds since the last post, by the server's clock; none before
   * the first.
   */
  heard_ms_ago: number | null;
  engine: string | null;
  list: Array<Suggestion>;
};

/**
 * What one overlay page draws: a scene, named by the overlay kit (`board`,
 * `team`, `card`, ...), and what it needs to draw it (a team's id, a card's
 * text). The server checks its shape and size only; what a scene means is
 * the overlays'.
 */
export type Shot = {
  scene: string;
  params: Record<string, unknown>;
};

/**
 * The show, as its reader is served it: whole for staff, and for a key only
 * what its page draws. What the director readies, and what undo would put
 * back, go to staff and the desk alone; an overlay reads which feeds are
 * likely to go on air next, and nothing else of it.
 */
export type Show = {
  /**
   * Grows with every move; a move names the version it was made on.
   */
  version: number;
  program: Shot;
  /**
   * What the director has ready to take. Staff and the desk only.
   */
  preview?: Shot;
  /**
   * The feeds likely to go on air next, or null. An overlay only.
   */
  next?: NextFeeds | null;
  /**
   * What undo puts back on air, or null. Staff and the desk only.
   */
  previous?: Shot | null;
  held: boolean;
  /**
   * The run the director keeps on the ticker, past its time.
   */
  pinned_run: number | null;
  /**
   * Epoch milliseconds program last changed.
   */
  on_air_at_ms: number | null;
  /**
   * Epoch milliseconds the director last moved by hand.
   */
  manual_at_ms: number | null;
  /**
   * The last high story that went on air: what a replay replays.
   */
  aired: Aired | null;
  /**
   * The replay on air, while it is.
   */
  replay: ReplayOnAir | null;
  /**
   * Epoch milliseconds of the last move; null before the first.
   */
  changed_at_ms: number | null;
  /**
   * Who made the last move: `auto:` and who turned Auto on for one of
   * Auto's. Staff only.
   */
  changed_by?: string;
  /**
   * Auto as it stands. Staff only: who turned it on is the desk's.
   */
  auto?: Auto;
  /**
   * The replay the console may take now. Staff only.
   */
  replay_offer?: ReplayOffer;
  /**
   * Why no replay is offered, when none is. Staff only.
   */
  replay_unoffered?: Unoffered;
};

/**
 * A slate as stored and drawn.
 */
export type Slate = {
  theme: string;
  background: Background;
  /**
   * The list order is the drawing order: the last is on top.
   */
  blocks: Array<Block>;
};

/**
 * The contest's slates.
 */
export type SlateList = {
  slates: Array<SlateSummary>;
  /**
   * The most slates a contest keeps.
   */
  max: number;
};

/**
 * One slate as listed: what the console and the editor pick from.
 */
export type SlateSummary = {
  id: number;
  name: string;
  version: number;
  /**
   * Epoch milliseconds.
   */
  changed_at_ms: number;
  changed_by: string;
  /**
   * The broadcast pictures it draws, by hash.
   */
  pictures: Array<string>;
};

/**
 * One sponsor's logo.
 */
export type Sponsor = {
  asset: string;
  /**
   * The logo's average luminance, 0 (black) to 1 (white), measured by
   * the browser that added it: a dark logo on a dark frame is drawn on a
   * light plate.
   */
  luma: number;
};

/**
 * How much a story matters, coarsely: all a reader needs besides the order.
 */
export type Stakes = "high" | "normal" | "filler";

/**
 * The kit at a version. A contest that never saved one has the empty kit
 * at version 0.
 */
export type StoredKit = {
  version: number;
  kit: Kit;
};

/**
 * One slate at one version.
 */
export type StoredSlate = {
  id: number;
  name: string;
  version: number;
  slate: Slate;
};

/**
 * The groups at a version. A contest that never saved any has the starting
 * groups at version 0.
 */
export type StoredVenue = {
  version: number;
  plan: VenuePlan;
};

/**
 * One suggestion as the engine writes it.
 */
export type Suggestion = {
  /**
   * Stable while the story lasts.
   */
  id: string;
  shot: Shot;
  reason: Reason;
  stakes: Stakes;
  /**
   * Contest seconds after which the story is no news.
   */
  expires_at_seconds: number;
  /**
   * When the verdict that made the story was given, epoch milliseconds
   * on the server's clock, as the run feed told the engine. A replay is
   * cut around it; an engine older than replays sends none.
   */
  verdict_at_ms?: number;
};

/**
 * A team a machine can be assigned.
 */
export type TeamChoice = {
  user_id: number;
  username: string;
  display_name: string;
  room: string | null;
  seat: string | null;
};

export type TeamCrib = {
  user_id: number;
  pronunciation: string;
};

/**
 * A team and its two feeds.
 */
export type TeamFeedStatus = {
  user_id: number;
  username: string;
  display_name: string;
  room: string | null;
  seat: string | null;
  cam: FeedStatus;
  screen: FeedStatus;
  /**
   * The small copies the console's feed wall plays.
   */
  cam_thumb: FeedStatus;
  screen_thumb: FeedStatus;
};

/**
 * Whether the slates draw light text on a dark frame or the reverse.
 */
export type Tone = "dark" | "light";

/**
 * Why no replay is offered, for the console to say.
 */
export type Unoffered = "no-story" | "expired" | "results-held" | "results-unknown" | "not-recorded" | "feed-dropped" | "clip-missing";

export type UpdateScreen = {
  name: string;
  group: string;
  /**
   * Its own item; null shows its group's.
   */
  item: VenueItem | null;
};

/**
 * The venue for the Screens page.
 */
export type Venue = {
  version: number;
  plan: VenuePlan;
  /**
   * Every screen, paired or waiting with its code.
   */
  screens: Array<VenueScreen>;
};

/**
 * A set of screens shown the same thing, unless a screen has its own.
 */
export type VenueGroup = {
  /**
   * `hall`, `lobby` and `teams` are the starting groups, which the
   * studio names in the reader's language while `name` is empty.
   */
  id: string;
  name: string;
  item: VenueItem;
};

/**
 * What a screen shows.
 */
export type VenueItem = {
  "kind": "program"
} | {
  "kind": "shot";
  shot: Shot;
};

/**
 * A contest's groups, in the order the Screens page shows them.
 */
export type VenuePlan = {
  groups: Array<VenueGroup>;
};

/**
 * One screen as the Screens page lists it. A waiting screen has no name
 * and shows `code`.
 */
export type VenueScreen = {
  id: number;
  name: string | null;
  group: string | null;
  item: VenueItem | null;
  code: string | null;
  /**
   * Epoch milliseconds the screen was paired at; absent while it waits.
   */
  paired_at_ms: number | null;
  /**
   * Epoch milliseconds the screen last asked.
   */
  seen_at_ms: number;
  report: ScreenReport | null;
  /**
   * The browser it runs in, as it names itself.
   */
  agent: string | null;
  /**
   * The broadcast key made for it when it was paired.
   */
  key_id: number | null;
  /**
   * Its key waits for it to pick it up.
   */
  key_waiting: boolean;
};

/**
 * A move that says no more than the show it was made on.
 */
export type Versioned = {
  /**
   * The show version the console read.
   */
  version: number;
};

/**
 * A warm team and its strongest reason.
 */
export type WarmTeam = {
  user_id: number;
  why: WarmWhy;
};

/**
 * Why a team is warm, from kept longest to dropped first past the ceiling.
 */
export type WarmWhy = "program" | "preview" | "venue" | "auto" | "selected" | "top" | "hovered" | "lingering";

/** What each route answers with, and the body it reads. */
export interface Routes {
  'GET /api/plugins/studio/contests/{contest_id}/show': {
    answer: Show;
  };
  'POST /api/plugins/studio/contests/{contest_id}/preview': {
    answer: Show;
    body: PreviewRequest;
  };
  'POST /api/plugins/studio/contests/{contest_id}/take': {
    answer: Show;
    body: Versioned;
  };
  'POST /api/plugins/studio/contests/{contest_id}/undo': {
    answer: Show;
    body: Versioned;
  };
  'POST /api/plugins/studio/contests/{contest_id}/hold': {
    answer: Show;
    body: HoldRequest;
  };
  'POST /api/plugins/studio/contests/{contest_id}/auto/on': {
    answer: Show;
    body: Versioned;
  };
  'POST /api/plugins/studio/contests/{contest_id}/auto/off': {
    answer: Show;
    body: Versioned;
  };
  'POST /api/plugins/studio/contests/{contest_id}/auto/pause': {
    answer: Show;
    body: AutoPauseRequest;
  };
  'POST /api/plugins/studio/contests/{contest_id}/pin': {
    answer: Show;
    body: PinRequest;
  };
  'GET /api/plugins/studio/contests/{contest_id}/log': {
    answer: Log;
  };
  'GET /api/plugins/studio/contests/{contest_id}/log/export': {
    answer: LogExport;
  };
  'GET /api/plugins/studio/contests/{contest_id}/slates': {
    answer: SlateList;
  };
  'POST /api/plugins/studio/contests/{contest_id}/slates': {
    answer: StoredSlate;
    body: CreateSlate;
  };
  'GET /api/plugins/studio/contests/{contest_id}/slates/{slate_id}': {
    answer: StoredSlate;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/slates/{slate_id}': {
    answer: StoredSlate;
    body: SaveSlate;
  };
  'DELETE /api/plugins/studio/contests/{contest_id}/slates/{slate_id}': {
    answer: null;
  };
  'POST /api/plugins/studio/contests/{contest_id}/slates/{slate_id}/update-on-air': {
    answer: Show;
    body: Versioned;
  };
  'GET /api/plugins/studio/contests/{contest_id}/venue': {
    answer: Venue;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/venue': {
    answer: StoredVenue;
    body: SaveVenue;
  };
  'POST /api/plugins/studio/contests/{contest_id}/venue/pair': {
    answer: ScreenId;
    body: PairScreen;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/venue/screens/{screen_id}': {
    answer: ScreenId;
    body: UpdateScreen;
  };
  'DELETE /api/plugins/studio/contests/{contest_id}/venue/screens/{screen_id}': {
    answer: ForgottenScreen;
  };
  'POST /api/plugins/studio/contests/{contest_id}/venue/screens/{screen_id}/identify': {
    answer: Done;
  };
  'POST /api/plugins/studio/contests/{contest_id}/venue/waiting/clear': {
    answer: ClearedScreens;
  };
  'POST /api/plugins/studio/venue/hello': {
    answer: Hello;
    body: HelloRequest;
  };
  'GET /api/plugins/studio/contests/{contest_id}/kit': {
    answer: StoredKit;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/kit': {
    answer: StoredKit;
    body: SaveKit;
  };
  'GET /api/plugins/studio/contests/{contest_id}/floor': {
    answer: Floor;
  };
  'GET /api/plugins/studio/contests/{contest_id}/crib': {
    answer: Crib;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/problems/{problem_id}/note': {
    answer: DeskNote;
    body: DeskNote;
  };
  'GET /api/plugins/studio/contests/{contest_id}/presets': {
    answer: Presets;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/presets': {
    answer: Presets;
    body: Presets;
  };
  'GET /api/plugins/studio/contests/{contest_id}/feeds': {
    answer: FeedSettings;
  };
  'GET /api/plugins/studio/contests/{contest_id}/activity': {
    answer: ActivityFeed;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/feeds': {
    answer: FeedSettings;
    body: FeedsRequest;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/feeds/screens-while-held': {
    answer: FeedSettings;
    body: ScreensWhileHeld;
  };
  'GET /api/plugins/studio/contests/{contest_id}/feeds/token': {
    answer: FeedToken;
  };
  'GET /api/plugins/studio/contests/{contest_id}/suggestions': {
    answer: Served;
  };
  'POST /api/plugins/studio/contests/{contest_id}/feeds/looking': {
    answer: Looking;
    body: LookingRequest;
  };
  'GET /api/plugins/studio/contests/{contest_id}/relay/feeds': {
    answer: RelayStatus;
  };
  'GET /api/plugins/studio/contests/{contest_id}/capture': {
    answer: CaptureView;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/capture': {
    answer: CaptureView;
    body: CaptureSwitch;
  };
  'POST /api/plugins/studio/contests/{contest_id}/capture/code': {
    answer: CaptureView;
  };
  'POST /api/plugins/studio/contests/{contest_id}/capture/code/revoke': {
    answer: CaptureView;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/capture/agents/{agent_id}': {
    answer: CaptureView;
    body: Assignment;
  };
  'POST /api/plugins/studio/contests/{contest_id}/capture/agents/{agent_id}/forget': {
    answer: CaptureView;
  };
  'POST /api/plugins/studio/contests/{contest_id}/capture/agents/{agent_id}/confirm': {
    answer: CaptureView;
  };
  'POST /api/plugins/studio/contests/{contest_id}/capture/confirm': {
    answer: CaptureView;
    body: ConfirmedMachines;
  };
  'POST /api/plugins/studio/contests/{contest_id}/capture/seats': {
    answer: SeatsAnswer;
  };
  'GET /api/plugins/studio/contests/{contest_id}/recording': {
    answer: RecordingView;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/recording': {
    answer: RecordingView;
    body: RecordingSetting;
  };
  'POST /api/plugins/studio/contests/{contest_id}/recording/delete': {
    answer: RecordingView;
  };
  'POST /api/plugins/studio/contests/{contest_id}/recording/relays/{instance}/forget': {
    answer: RecordingView;
  };
  'POST /api/plugins/studio/contests/{contest_id}/recording/playback/{user_id}': {
    answer: PlaybackGrant;
  };
  'GET /api/plugins/studio/contests/{contest_id}/replay/token': {
    answer: ReplayGrant;
  };
  'POST /api/plugins/studio/contests/{contest_id}/replay/end': {
    answer: ReplayEnded;
    body: ReplayEndRequest;
  };
  'GET /api/plugins/studio/contests/{contest_id}/recording/notice': {
    answer: RecordingNotice | null;
  };
  'GET /api/plugins/studio/contests/{contest_id}/danmaku': {
    answer: Danmaku;
  };
  'PUT /api/plugins/studio/contests/{contest_id}/danmaku': {
    answer: Danmaku;
    body: DanmakuSwitch;
  };
  'POST /api/plugins/studio/contests/{contest_id}/danmaku/token': {
    answer: DanmakuToken;
  };
  'POST /api/plugins/studio/contests/{contest_id}/danmaku/preview': {
    answer: Show;
    body: DanmakuPick;
  };
  'POST /api/plugins/studio/contests/{contest_id}/danmaku/off': {
    answer: Show;
    body: Versioned;
  };
}
