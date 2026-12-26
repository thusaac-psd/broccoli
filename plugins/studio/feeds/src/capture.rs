//! The capture agent: runs on a contestant machine and sends its team's
//! screen and webcam to the contest's media relay.
//!
//! A machine enrols once with the contest's enrolment code and keeps the
//! secret studio answers in its state directory. Every beat it reports how
//! it stands and studio answers its orders: the team it captures, where to
//! publish and with which token, or why it captures nothing now. The agent
//! runs the machine's own ffmpeg for each feed, at the contestant's own
//! CPU priority, restarts a feed that stops with a growing wait, and
//! follows a webcam unplugged and plugged back in.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::activity::{self, Blame, Meter};
use crate::devices::{Devices, Input};
use crate::gate::{self, Gate, Heard, Lane};
use crate::notice::{self, Telling, Told};
use crate::pace::{self, CpuTimes, Rate, Sent};
use crate::relay::{Refusal, Refused};
use crate::replay::{self, Replays};

/// The file in the state directory that holds the enrolment.
pub const STATE_FILE: &str = "agent.json";

/// How often the agent beats until studio says otherwise.
const DEFAULT_BEAT: Duration = Duration::from_secs(10);

/// How often the agent checks its feeds between beats.
const SUPERVISE_EVERY: Duration = Duration::from_secs(1);

/// The waits before restarting a feed that stopped, by how many times in a
/// row it has.
pub(crate) const RESTART_WAITS: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

/// A feed that ran this long was healthy: its next stop waits the least.
pub(crate) const HEALTHY_AFTER: Duration = Duration::from_secs(30);

/// A webcam that stops within this long of starting refused what it was
/// asked for; after two such stops it is taken as it comes.
const REFUSED_WITHIN: Duration = Duration::from_secs(5);
/// The least a feed runs before studio may have it started again to bring
/// back a lost small copy, so a copy that keeps failing restarts its feed
/// at most this often.
const RESPAWN_AFTER: Duration = Duration::from_secs(60);
/// How many times a feed is started again for its lost small copy before
/// the agent gives up on the copy and says so: a copy that never comes back
/// costs the feed a blip a minute for nothing.
const RESPAWN_TRIES: u32 = 3;

/// Bringing back one feed's lost small copy: how many restarts it took so
/// far, and whether the agent gave up.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct CopyRetry {
    tries: u32,
    gave_up: bool,
}

impl CopyRetry {
    /// Whether to start the feed again now: studio asks (`asked`) for its
    /// running feed that has run `ran` long. A feed studio stops asking
    /// for got its copy back, or went on air: its tries start over.
    fn restart(&mut self, asked: bool, running: bool, ran: Duration) -> bool {
        if !asked {
            *self = Self::default();
            return false;
        }
        if self.gave_up || !running || ran < RESPAWN_AFTER {
            return false;
        }
        if self.tries >= RESPAWN_TRIES {
            self.gave_up = true;
            return false;
        }
        self.tries += 1;
        true
    }
}

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// The enrolment a machine keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enrolment {
    pub server: String,
    pub contest_id: i32,
    pub secret: String,
}

/// How a feed is encoded, as studio orders it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Encode {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub kbps: u32,
    pub keyframe_secs: u32,
}

/// What studio answers a beat with.
#[derive(Debug, Clone, Deserialize)]
pub struct Orders {
    pub contest_id: i32,
    pub hostname: String,
    /// Why it captures nothing, such as `unassigned` or `paused`.
    pub idle: Option<String>,
    /// Where it publishes, such as `rtsp://10.0.0.5:8554`.
    pub publish_base: Option<String>,
    pub publish_token: Option<String>,
    pub cam_path: Option<String>,
    pub screen_path: Option<String>,
    /// Where each feed's small copy for the console's feed wall goes: the
    /// same ffmpeg sends it, so the machine captures each source once.
    #[serde(default)]
    pub cam_thumb_path: Option<String>,
    #[serde(default)]
    pub screen_thumb_path: Option<String>,
    pub webcam: Encode,
    pub screen: Encode,
    /// How the small copies are encoded; none from a studio that asks for
    /// none.
    #[serde(default)]
    pub thumb: Option<Encode>,
    /// The feeds, `cam` or `screen`, whose small copy the relay lost: the
    /// agent starts that feed's ffmpeg again. Studio asks only while the
    /// team is off air, since the feed blips.
    #[serde(default)]
    pub respawn: Vec<String>,
    /// Whether the contest measures screen activity: the screen's small
    /// copy also goes through the meter, and the beat carries its value.
    #[serde(default)]
    pub activity: bool,
    /// With on-demand feeds on, the relay's order hub: the full feeds go
    /// only while it says so ([`crate::gate`]).
    #[serde(default)]
    pub hub: Option<String>,
    /// Whether to keep the webcam's last minutes in memory, for the clips
    /// the hub orders ([`crate::replay`]).
    pub replays: bool,
    /// The server's clock, epoch milliseconds: clips are named by it.
    pub now_ms: i64,
    pub beat_secs: u32,
}

/// What the agent reports with each beat.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    pub cameras: Vec<String>,
    pub screen: bool,
    /// The screen is not captured because the desktop runs on Wayland:
    /// the lab image must sign in to Xorg.
    pub wayland: bool,
    /// Whether each feed goes out: its ffmpeg runs and has sent a frame.
    pub cam_running: bool,
    pub screen_running: bool,
    pub restarts: u32,
    pub last_error: Option<String>,
    pub version: String,
    /// Its ffmpeg has no tee muxer, so it sends no small copies.
    pub no_tee: bool,
    /// The feeds, `cam` or `screen`, whose lost small copy it gave up
    /// bringing back.
    pub copy_lost: Vec<String>,
    /// It cannot measure screen activity: its ffmpeg lacks the meter's
    /// filters, or the screen's ffmpeg kept stopping at once with the meter
    /// and now runs without it.
    pub no_meter: bool,
    /// How much the screen changes against its own last 10 minutes, from 0
    /// to [`activity::CLAMP`]: none while the contest does not measure it,
    /// the screen or its small copy is not sent, the first minute fills
    /// the baseline, or steady motion such as a video is held.
    pub activity: Option<f64>,
    /// It holds its long poll on the relay's order hub.
    pub hub: bool,
    /// Why it sends every feed full though on-demand is on.
    pub fallback: Option<String>,
    /// Each running feed's frames a second over the last 10 s against the
    /// rate it is encoded at, once it has run that long.
    pub rates: Vec<Rate>,
    /// The share of all its cores busy since the last beat, from 0 to 1;
    /// none where it cannot tell.
    pub cpu_busy: Option<f64>,
    /// How many seconds back the webcam kept for replays reaches without a
    /// break; none while it keeps none.
    pub replay_secs: Option<f64>,
    /// The machine's name now, and [`machine_id`]: studio tells by them two
    /// machines that share one enrolment.
    pub hostname: String,
    pub machine_id: String,
}

/// Whether this platform follows on-demand feeds: the gate is checked on
/// Linux lab machines; elsewhere every feed goes at full rate.
pub const ON_DEMAND: bool = cfg!(target_os = "linux");

/// What a machine that cannot follow on-demand feeds says in its beat.
pub const ON_DEMAND_UNSUPPORTED: &str =
    "on-demand feeds run on Linux machines; this one sends every feed at full rate";

/// The two feeds a machine sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cam,
    Screen,
}

impl Kind {
    /// How studio's orders name the feed.
    fn key(self) -> &'static str {
        match self {
            Kind::Cam => "cam",
            Kind::Screen => "screen",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Cam => "webcam",
            Kind::Screen => "screen",
        }
    }
}

/// How the agent runs.
pub struct CaptureOptions {
    /// The directory that holds the enrolment.
    pub dir: PathBuf,
    pub ffmpeg: PathBuf,
    /// Whether `ffmpeg` has the tee muxer the small copies need; without
    /// it the feeds go alone.
    pub tee: bool,
    /// Whether `ffmpeg` has the filters the activity meter runs; without
    /// them the screen goes without the meter.
    pub meter: bool,
    pub devices: Box<dyn Devices>,
    /// The wait added before falling back to every feed full and before
    /// cooling again ([`gate::SPREAD`]); none draws it at random, as every
    /// machine does. A test sets it so its waits are known.
    pub hub_spread: Option<Duration>,
}

/// Reads the enrolment kept in `dir`, if the machine has enrolled.
pub fn load(dir: &Path) -> anyhow::Result<Option<Enrolment>> {
    let file = dir.join(STATE_FILE);
    match std::fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .with_context(|| format!("reading {}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", file.display())),
    }
}

/// Keeps `enrolment` in `dir`, readable by its owner only.
pub fn save(dir: &Path, enrolment: &Enrolment) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let file = dir.join(STATE_FILE);
    let text = serde_json::to_string_pretty(enrolment).context("the enrolment")?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options
        .open(&file)
        .with_context(|| format!("writing {}", file.display()))?;
    std::io::Write::write_all(&mut out, text.as_bytes())
        .with_context(|| format!("writing {}", file.display()))?;
    Ok(())
}

/// This machine's name, as studio lists it.
pub fn hostname() -> String {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    #[cfg(not(windows))]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .unwrap_or_default();
    name.trim().to_string()
}

/// A hash of the machine's own id, or nothing where it has none. Hashed, as
/// `machine-id(5)` asks of a program that shows the id to others.
pub fn machine_id() -> String {
    std::fs::read_to_string("/etc/machine-id")
        .map(|id| hash_id(&id))
        .unwrap_or_default()
}

fn hash_id(id: &str) -> String {
    let id = id.trim();
    if id.is_empty() {
        return String::new();
    }
    hex::encode(Sha256::digest(format!("broccoli-capture {id}")))
}

fn client() -> anyhow::Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .context("the HTTP client")
}

/// Enrols this machine as `hostname` with the contest's enrolment `code`.
/// One that still holds an enrolment on this server sends its `secret`: the
/// server keeps that enrolment as it is, unless the code is another
/// contest's, and takes it alone with no code.
pub async fn enrol(
    server: &str,
    code: &str,
    hostname: &str,
    secret: Option<&str>,
) -> anyhow::Result<Enrolment> {
    #[derive(Deserialize)]
    struct Enrolled {
        contest_id: i32,
        secret: String,
    }
    let server = server.trim_end_matches('/').to_string();
    let res = client()?
        .post(format!(
            "{server}/api/v1/p/studio/api/plugins/studio/capture/enrol"
        ))
        .json(&serde_json::json!({
            "code": code.trim(),
            "hostname": hostname,
            "secret": secret.unwrap_or_default(),
        }))
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("reaching {server}"))?;
    let status = res.status();
    if status.is_client_error() {
        let refusal: Refusal = res.json().await.unwrap_or_default();
        return Err(Refused(format!(
            "the server refused the enrolment ({status} {}): {}",
            refusal.code, refusal.message
        ))
        .into());
    }
    if !status.is_success() {
        anyhow::bail!("the server answered {status} to the enrolment");
    }
    let enrolled: Enrolled = res.json().await.context("the enrolment answer")?;
    Ok(Enrolment {
        server,
        contest_id: enrolled.contest_id,
        secret: enrolled.secret,
    })
}

/// Whether an ffmpeg `-encoders` or `-muxers` listing has `name`.
fn listed(listing: &str, name: &str) -> bool {
    listing
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some(name))
}

/// What `ffmpeg` lacks of what the agent needs, from its `-encoders` and
/// `-muxers` listings: the H.264 encoder and RTSP output.
pub fn ffmpeg_lacks(encoders: &str, muxers: &str) -> Vec<&'static str> {
    let mut lacks = Vec::new();
    if !listed(encoders, "libx264") {
        lacks.push("the libx264 encoder");
    }
    if !listed(muxers, "rtsp") {
        lacks.push("RTSP output");
    }
    lacks
}

/// Whether a `-muxers` listing has the tee muxer, which sends a feed and its
/// small copy from one capture.
pub fn has_tee(muxers: &str) -> bool {
    listed(muxers, "tee")
}

/// The filters the activity meter runs ([`activity::METER_FILTER`]).
const METER_FILTERS: [&str; 5] = [
    "extractplanes",
    "tblend",
    "signalstats",
    "metadata",
    "nullsink",
];

/// Whether a `-filters` listing has every filter the activity meter runs.
pub fn has_meter(filters: &str) -> bool {
    METER_FILTERS.iter().all(|name| listed(filters, name))
}

/// Whether the ffmpeg at `path` can run the activity meter. One that cannot
/// be asked counts as without it.
pub fn ffmpeg_meter(path: &Path) -> bool {
    std::process::Command::new(path)
        .args(["-hide_banner", "-filters"])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|out| has_meter(&String::from_utf8_lossy(&out.stdout)))
}

/// Whether the ffmpeg at `path` has the tee muxer. One that cannot be asked
/// counts as without it; [`ffmpeg_problem`] says why it cannot run.
pub fn ffmpeg_tee(path: &Path) -> bool {
    std::process::Command::new(path)
        .args(["-hide_banner", "-muxers"])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|out| has_tee(&String::from_utf8_lossy(&out.stdout)))
}

/// The ffmpeg package with libx264 and RTSP output on each common lab
/// distribution: Fedora's own `ffmpeg-free` lacks libx264.
pub const FFMPEG_PACKAGES: &str = "Debian or Ubuntu: apt install ffmpeg; \
     Fedora: dnf install ffmpeg from RPM Fusion (not ffmpeg-free); \
     Arch: pacman -S ffmpeg";

/// Why the ffmpeg at `path` cannot send feeds, if it cannot.
pub fn ffmpeg_problem(path: &Path) -> Option<String> {
    let listing = |what: &str| {
        std::process::Command::new(path)
            .args(["-hide_banner", what])
            .stdin(Stdio::null())
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    match (listing("-encoders"), listing("-muxers")) {
        (Ok(encoders), Ok(muxers)) => {
            let lacks = ffmpeg_lacks(&encoders, &muxers);
            (!lacks.is_empty()).then(|| {
                format!(
                    "{} has no {}; install a full ffmpeg ({FFMPEG_PACKAGES})",
                    path.display(),
                    lacks.join(" and no ")
                )
            })
        }
        (Err(e), _) | (_, Err(e)) => Some(format!(
            "cannot run ffmpeg ({}): {e}; install it ({FFMPEG_PACKAGES}) or pass --ffmpeg",
            path.display()
        )),
    }
}

/// The output arguments that encode a feed for the relay and publish it to
/// `url`: H.264 with no B-frames at a steady rate, so WebRTC plays it with
/// little delay, on one thread. With a `thumb`, the same capture is also
/// encoded small and sent to its own address; that copy failing never stops
/// the feed itself.
/// The arguments that encode and publish a capture to `url`, with its small
/// copy to `thumb`'s path if any. With `meter`, the small copy also goes
/// through the activity meter ([`activity::METER_FILTER`]), which prints one
/// line a frame on standard output; without it the graph has no meter at
/// all. The meter needs the small copy, so with no `thumb` it is not run.
pub fn output_args(
    encode: &Encode,
    url: &str,
    thumb: Option<(&Encode, &str)>,
    meter: bool,
) -> Vec<String> {
    let common = [
        "-an",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-tune",
        "zerolatency",
        "-profile:v",
        "baseline",
        "-bf",
        "0",
        "-sc_threshold",
        "0",
        "-threads",
        "1",
    ]
    .map(String::from);
    let Some((small, thumb_url)) = thumb else {
        let mut args = vec!["-vf".to_string(), filter(encode)];
        args.extend(common);
        args.extend(rate_args(encode, None));
        if url.starts_with("tcp://") {
            args.extend(["-f", "mpegts", url].map(String::from));
        } else {
            args.extend(["-f", "rtsp", "-rtsp_transport", "tcp", url].map(String::from));
        }
        return args;
    };
    let mut args = vec![
        "-filter_complex".to_string(),
        if meter {
            format!(
                "[0:v]split=2[feed][thumb];[feed]{}[main];[thumb]{},split=2[small][m];[m]{}",
                filter(encode),
                small_filter(small),
                activity::METER_FILTER
            )
        } else {
            format!(
                "[0:v]split=2[feed][thumb];[feed]{}[main];[thumb]{}[small]",
                filter(encode),
                small_filter(small)
            )
        },
        "-map".to_string(),
        "[main]".to_string(),
        "-map".to_string(),
        "[small]".to_string(),
    ];
    args.extend(common);
    args.extend(rate_args(encode, Some(0)));
    args.extend(rate_args(small, Some(1)));
    args.extend(["-r:v:1".to_string(), small.fps.to_string()]);
    // The full feed goes to the relay, or with on-demand feeds to the
    // agent's own loopback socket ([`crate::gate`]) as MPEG-TS.
    let main = if url.starts_with("tcp://") {
        "f=mpegts"
    } else {
        "f=rtsp:rtsp_transport=tcp"
    };
    args.extend([
        "-f".to_string(),
        "tee".to_string(),
        format!(
            "[select=\\'v:0\\':{main}]{url}|\
             [select=\\'v:1\\':f=rtsp:rtsp_transport=tcp:onfail=ignore]{thumb_url}"
        ),
    ]);
    args
}

/// The filter that fits a capture to `encode`'s size and rate.
fn filter(encode: &Encode) -> String {
    format!("fps={},{}", encode.fps, fit(encode))
}

/// The filter of a small copy: the first frame of each of its intervals,
/// dropped to the rate before scaling, so it scales only the frames it
/// sends. The `fps` filter would hold each frame until the next one, half a
/// second at 2 a second, and ffmpeg holds the feed beside it for as long:
/// the live feed would lag by a quarter of a second.
fn small_filter(small: &Encode) -> String {
    let fps = small.fps;
    format!(
        "select='isnan(prev_selected_t)+gt(floor(t*{fps}),floor(prev_selected_t*{fps}))',{}",
        fit(small)
    )
}

/// The filter that fits a frame to `encode`'s size, with bars where the
/// shapes differ.
fn fit(encode: &Encode) -> String {
    let Encode { width, height, .. } = *encode;
    format!(
        "scale={width}:{height}:force_original_aspect_ratio=decrease,\
         pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,format=yuv420p"
    )
}

/// The keyframe and rate arguments for `encode`, for output video stream
/// `stream`, or for the only one.
fn rate_args(encode: &Encode, stream: Option<u8>) -> Vec<String> {
    let gop = (encode.fps * encode.keyframe_secs).max(1).to_string();
    let rate = format!("{}k", encode.kbps);
    let flag = |name: &str| match stream {
        None => name.to_string(),
        Some(n) => format!("{}:v:{n}", name.trim_end_matches(":v")),
    };
    vec![
        flag("-g"),
        gop.clone(),
        flag("-keyint_min"),
        gop,
        flag("-b:v"),
        rate.clone(),
        flag("-maxrate"),
        rate.clone(),
        flag("-bufsize"),
        rate,
    ]
}

/// Where a feed publishes: `path` under `base`, signed in with `token`.
pub fn publish_url(base: &str, path: &str, token: &str) -> String {
    let base = base.trim_end_matches('/');
    let (scheme, rest) = base.split_once("://").unwrap_or(("rtsp", base));
    format!("{scheme}://agent:{token}@{rest}/{path}")
}

/// `text` with a publish token (`agent:…@` in an address) taken out, so an
/// ffmpeg error that quotes its address never reaches the log or studio.
pub fn redact(text: &str) -> String {
    const MARK: &str = "agent:";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        let value = at + MARK.len();
        out.push_str(&rest[..value]);
        match rest[value..].find('@') {
            Some(end) => {
                out.push('…');
                rest = &rest[value + end..];
            }
            None => {
                rest = &rest[value..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// What one feed should run: its input and encoding, and where it goes.
/// The token is left out, since it changes every beat while the running
/// feed, already signed in, carries on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Want {
    input: Input,
    encode: Encode,
    base: String,
    path: String,
    /// The small copy for the feed wall: how it is encoded and its path.
    thumb: Option<(Encode, String)>,
    /// The orders ask for the activity meter; the feed runs it unless it
    /// is blamed for the feed stopping at once ([`Blame`]).
    meter: bool,
    /// On-demand: the full feed goes to the agent's gate, which passes it to
    /// the relay only while it is warm ([`crate::gate`]).
    gated: bool,
}

/// One feed and the ffmpeg that sends it.
struct Feed {
    kind: Kind,
    want: Option<Want>,
    /// The webcam's name, for a plain retry of the same camera.
    camera: Option<String>,
    child: Option<Child>,
    started: Instant,
    stops: usize,
    quick_stops: usize,
    /// Take the webcam as it comes: it refused what it was asked for.
    plain: bool,
    retry_at: Instant,
    error: Arc<Mutex<Option<String>>>,
    copy: CopyRetry,
    /// The screen's activity meter while the feed measures it.
    meter: Arc<Mutex<Meter>>,
    /// Whether the meter is to blame for the screen stopping at once, and
    /// so whether it runs: the feed still goes when it is.
    blame: Blame,
    /// With on-demand feeds, the gate the full feed goes through.
    gate: Option<Gate>,
    /// Where the gate publishes: the relay's address with the latest
    /// publish token.
    target: watch::Sender<Option<String>>,
    /// ffmpeg said its small copy's output failed and it carries on
    /// without it ([`COPY_FAILED`]).
    copy_failed: Arc<AtomicBool>,
    /// The frames its ffmpeg has sent.
    sent: Arc<Mutex<Sent>>,
}

impl Feed {
    fn new(kind: Kind) -> Self {
        let now = Instant::now();
        Self {
            kind,
            want: None,
            camera: None,
            child: None,
            started: now,
            stops: 0,
            quick_stops: 0,
            plain: false,
            retry_at: now,
            error: Arc::new(Mutex::new(None)),
            copy: CopyRetry::default(),
            meter: Arc::new(Mutex::new(Meter::default())),
            blame: Blame::default(),
            gate: None,
            target: watch::channel(None).0,
            copy_failed: Arc::new(AtomicBool::new(false)),
            sent: Arc::new(Mutex::new(Sent::new(now))),
        }
    }

    fn running(&self) -> bool {
        self.child.is_some()
    }

    /// Whether its ffmpeg runs and has sent a frame: one that waits on a
    /// stuck camera or a relay it cannot reach captures nothing.
    fn sending(&self) -> bool {
        self.running() && self.sent.lock().is_ok_and(|sent| sent.any())
    }

    /// Whether its ffmpeg runs on without sending ([`Sent::stalled`]).
    fn stalled(&self, now: Instant) -> bool {
        self.running() && self.sent.lock().is_ok_and(|sent| sent.stalled(now))
    }

    /// The activity value to report: only while the feed runs and measures.
    fn activity(&self) -> Option<f64> {
        if !self.running() || !self.metering() {
            return None;
        }
        let value = self.meter.lock().ok()?.value()?;
        Some((value * 100.0).round() / 100.0)
    }

    /// Whether the feed's ffmpeg runs the meter: wanted, and not blamed.
    fn metering(&self) -> bool {
        self.want.as_ref().is_some_and(|want| want.meter) && self.blame.runs_meter()
    }

    /// Its measured rate, while it runs and once it has run long enough.
    fn rate(&self, now: Instant) -> Option<Rate> {
        let want = self.want.as_ref().filter(|_| self.running())?;
        let fps = self.sent.lock().ok()?.fps(now)?;
        Some(Rate {
            feed: self.kind.key().to_owned(),
            fps: (fps * 10.0).round() / 10.0,
            want: want.encode.fps,
        })
    }

    fn last_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|e| e.clone())
    }

    fn set_error(&self, error: Option<String>) {
        if let Ok(mut slot) = self.error.lock() {
            *slot = error;
        }
    }

    async fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill().await;
        }
    }
}

/// What ffmpeg's tee says when the small copy's output fails (the relay
/// restarted, or dropped the path) and it carries on with the full feed
/// alone: the second output, `[select='v:1']`.
const COPY_FAILED: &str = "Slave muxer #1 failed";

/// Where a feed keeps what its ffmpeg says: its last error line, whether
/// the small copy's output failed, and the frames it has sent.
struct Said {
    error: Arc<Mutex<Option<String>>>,
    copy_failed: Arc<AtomicBool>,
    sent: Arc<Mutex<Sent>>,
}

/// Starts ffmpeg for `want`, publishing with `token`.
///
/// ffmpeg runs at the agent's own CPU priority, the contestant's: niced, it
/// yields to a team's programs on every core and the feed starves, while at
/// the same priority it takes the share it needs, a cost only while every
/// core is busy.
fn spawn(
    ffmpeg: &Path,
    want: &Want,
    token: &str,
    gate: Option<&Gate>,
    said: Said,
    meter: Option<Arc<Mutex<Meter>>>,
) -> anyhow::Result<Child> {
    let Said {
        error,
        copy_failed,
        sent,
    } = said;
    copy_failed.store(false, Ordering::Relaxed);
    let url = match gate {
        Some(gate) => gate.url(),
        None => publish_url(&want.base, &want.path, token),
    };
    let thumb = want
        .thumb
        .as_ref()
        .map(|(encode, path)| (encode, publish_url(&want.base, path, token)));
    let mut command = Command::new(ffmpeg);
    command
        .args(["-hide_banner", "-nostdin", "-loglevel", "error"])
        .args(pace::PROGRESS_ARGS)
        .args(&want.input.args)
        .args(output_args(
            &want.encode,
            &url,
            thumb.as_ref().map(|(encode, url)| (*encode, url.as_str())),
            meter.is_some(),
        ))
        .envs(want.input.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(if meter.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    if let Ok(mut sent) = sent.lock() {
        sent.restarted(Instant::now());
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("starting {}", ffmpeg.display()))?;
    if let Some((stdout, meter)) = child.stdout.take().zip(meter) {
        if let Ok(mut meter) = meter.lock() {
            meter.restarted();
        }
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(mut meter) = meter.lock() {
                    meter.line(&line);
                }
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let line = line.trim();
                if pace::is_progress(line) {
                    if let Some(frames) = pace::frame_count(line)
                        && let Ok(mut sent) = sent.lock()
                    {
                        sent.frames(Instant::now(), frames);
                    }
                    continue;
                }
                let line = redact(line);
                if line.is_empty() {
                    continue;
                }
                warn!(target: "ffmpeg", "{line}");
                if line.contains(COPY_FAILED) {
                    copy_failed.store(true, Ordering::Relaxed);
                }
                if let Ok(mut slot) = error.lock() {
                    *slot = Some(line);
                }
            }
        });
    }
    Ok(child)
}

/// The wait before restarting a feed that has stopped `stops` times in a row.
fn restart_wait(stops: usize) -> Duration {
    wait_after(&RESTART_WAITS, stops)
}

/// The wait in `waits` after `stops` stops in a row: the last one once
/// they run out.
pub(crate) fn wait_after(waits: &[Duration], stops: usize) -> Duration {
    waits[stops.saturating_sub(1).min(waits.len() - 1)]
}

/// Why the agent stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Stopped,
}

/// Runs the agent with `enrolment` until `stop` is cancelled. Fails only
/// when studio no longer knows the machine ([`Refused`]), as after staff
/// forget it or it enrols again elsewhere.
pub async fn run(
    options: CaptureOptions,
    enrolment: Enrolment,
    stop: CancellationToken,
) -> anyhow::Result<Ended> {
    let client = client()?;
    let beat_url = format!(
        "{}/api/v1/p/studio/api/plugins/studio/capture/beat?secret={}",
        enrolment.server, enrolment.secret
    );
    let machine_id = machine_id();
    let mut feeds = [Feed::new(Kind::Cam), Feed::new(Kind::Screen)];
    let mut token: Option<String> = None;
    // Restarts of every feed's ffmpeg and of its on-demand publisher.
    let restarts = Arc::new(AtomicU32::new(0));
    let mut cpu_then = CpuTimes::now();
    let mut note: Option<String> = None;
    let mut cameras: Vec<String> = Vec::new();
    let mut screen_ok = false;
    let mut beat_every = DEFAULT_BEAT;
    let mut next_beat = Instant::now();
    let mut supervise = tokio::time::interval(SUPERVISE_EVERY);
    // The desktop last told that capture is on.
    let mut told: Option<Telling> = None;
    // On-demand: what the hub says, and its poll while there is a hub. The
    // spread is drawn once, so this machine falls back and returns at its
    // own moment, apart from the others.
    let spread = options.hub_spread.unwrap_or_else(|| {
        Duration::from_millis(rand::random_range(0..=gate::SPREAD.as_millis() as u64))
    });
    // Why the hub's last poll failed, for the beat.
    let hub_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let all_full = Heard {
        cam: true,
        screen: true,
        held: false,
        fallback: false,
        clip: None,
    };
    let replays = Arc::new(Replays::default());
    let (heard_tx, heard) = watch::channel(all_full);
    let mut hub: Option<(String, CancellationToken)> = None;
    let mut unsupported = false;
    info!(
        contest = enrolment.contest_id,
        "the capture agent is running"
    );
    loop {
        tokio::select! {
            () = stop.cancelled() => {
                for feed in &mut feeds {
                    feed.stop().await;
                    feed.gate = None;
                }
                if let Some((_, poll)) = hub.take() {
                    poll.cancel();
                }
                tell_stopped(options.devices.as_ref(), told.take());
                return Ok(Ended::Stopped);
            }
            _ = supervise.tick() => {}
        }
        let now = Instant::now();
        // A feed whose ffmpeg exited waits, then starts again; one that has
        // run a while is healthy, and its last error is done with.
        for feed in &mut feeds {
            // With on-demand, the small copy is the feed's one link to the
            // relay while it is cold, and the full feed goes to the agent's
            // own gate, which never fails: a small copy the relay lost
            // brings the feed's ffmpeg back at once while the feed is cold.
            // A warm feed may be on air, so it keeps running, and studio
            // asks for its copy back once it is off air.
            let warm = match feed.kind {
                Kind::Cam => heard.borrow().cam,
                Kind::Screen => heard.borrow().screen,
            };
            if feed.gate.is_some()
                && feed.running()
                && !warm
                && feed.copy_failed.swap(false, Ordering::Relaxed)
            {
                info!(
                    feed = feed.kind.name(),
                    "its small copy was lost while cold; starting the feed again"
                );
                feed.stop().await;
                feed.retry_at = now;
            }
            if feed.running() && feed.stops > 0 && now.duration_since(feed.started) >= HEALTHY_AFTER
            {
                feed.stops = 0;
                feed.set_error(None);
            }
            // A screen that runs healthy without the meter it was suspected
            // of stopping tries it once more; one that runs healthy with it
            // clears it.
            if feed.running()
                && feed.want.as_ref().is_some_and(|want| want.meter)
                && now.duration_since(feed.started) >= HEALTHY_AFTER
                && feed.blame.healthy()
            {
                info!("the screen runs without the activity meter; trying it again");
                feed.stop().await;
                feed.retry_at = now;
            }
            let exited = match feed.child.as_mut().map(Child::try_wait) {
                Some(Ok(Some(status))) => Some(status.to_string()),
                Some(Err(e)) => Some(e.to_string()),
                _ => feed.stalled(now).then(|| {
                    // Killed without waiting for it: one stuck in a camera
                    // driver may not go at once, and the other feed goes on.
                    if let Some(child) = feed.child.as_mut() {
                        let _ = child.start_kill();
                    }
                    format!("no new frame for {} s", pace::STALLED_AFTER.as_secs())
                }),
            };
            if let Some(status) = exited {
                feed.child = None;
                let ran = now.duration_since(feed.started);
                feed.stops = if ran >= HEALTHY_AFTER {
                    1
                } else {
                    feed.stops + 1
                };
                feed.quick_stops = if ran < REFUSED_WITHIN {
                    feed.quick_stops + 1
                } else {
                    0
                };
                if feed.kind == Kind::Cam && feed.quick_stops >= 2 && !feed.plain {
                    info!("the webcam refused the size asked for; taking it as it comes");
                    feed.plain = true;
                }
                if feed.want.as_ref().is_some_and(|want| want.meter)
                    && feed.blame.stopped(ran < REFUSED_WITHIN)
                {
                    if feed.blame.runs_meter() {
                        info!(
                            "the screen stops at once without the activity meter too; it goes back on"
                        );
                    } else {
                        warn!(
                            "the screen's ffmpeg stops at once with the activity meter; sending it without"
                        );
                        feed.meter = Arc::new(Mutex::new(Meter::default()));
                    }
                }
                restarts.fetch_add(1, Ordering::Relaxed);
                let wait = restart_wait(feed.stops);
                warn!(feed = feed.kind.name(), %status, ?wait, "the feed stopped; starting it again");
                if feed.last_error().is_none() {
                    feed.set_error(Some(format!(
                        "the {} feed stopped ({status})",
                        feed.kind.name()
                    )));
                }
                feed.retry_at = now + wait;
            }
        }

        if now >= next_beat {
            let cpu_now = CpuTimes::now();
            let cpu_busy = cpu_now
                .zip(cpu_then)
                .and_then(|(now, then)| now.busy_since(then));
            cpu_then = cpu_now;
            let report = Report {
                cameras: cameras.clone(),
                screen: screen_ok,
                wayland: note.as_deref() == Some(crate::devices::WAYLAND),
                cam_running: feeds[0].sending(),
                screen_running: feeds[1].sending(),
                restarts: restarts.load(Ordering::Relaxed),
                last_error: note
                    .clone()
                    .or_else(|| {
                        feeds
                            .iter()
                            .filter(|f| !f.sending())
                            .find_map(Feed::last_error)
                    })
                    .or_else(|| feeds.iter().find_map(Feed::last_error)),
                version: env!("CARGO_PKG_VERSION").to_string(),
                no_tee: !options.tee,
                copy_lost: feeds
                    .iter()
                    .filter(|feed| feed.copy.gave_up)
                    .map(|feed| feed.kind.key().to_owned())
                    .collect(),
                activity: feeds[1].activity(),
                no_meter: !options.meter || feeds[1].blame.proven(),
                hub: hub.is_some() && heard.borrow().held,
                fallback: if unsupported {
                    Some(ON_DEMAND_UNSUPPORTED.to_string())
                } else if let Some((url, _)) = hub.as_ref().filter(|_| heard.borrow().fallback) {
                    let why = hub_error.lock().ok().and_then(|e| e.clone());
                    Some(gate::fallback_why(url, why.as_deref()))
                } else {
                    None
                },
                rates: feeds.iter().filter_map(|feed| feed.rate(now)).collect(),
                cpu_busy,
                replay_secs: replays.kept_secs(),
                hostname: hostname(),
                machine_id: machine_id.clone(),
            };
            next_beat = now + beat_every;
            let sent = Instant::now();
            let answer = beat(&client, &beat_url, &report).await;
            let answered = Instant::now();
            match answer {
                Beat::Orders(orders) => {
                    replays.hear_clock(sent, answered, orders.now_ms);
                    beat_every = Duration::from_secs(u64::from(orders.beat_secs.max(1)));
                    next_beat = now + beat_every;
                    token = orders.publish_token.clone();
                    let found = options.devices.cameras(&orders.webcam);
                    cameras = found.iter().map(|c| c.name.clone()).collect();
                    let screen = options.devices.screen(&orders.screen);
                    screen_ok = screen.is_ok();
                    note = screen.as_ref().err().cloned();
                    let publish = orders.publish_base.clone().zip(token.clone());
                    // On-demand: follow the hub the orders name, on a
                    // platform that can; without one every feed goes full.
                    unsupported = orders.hub.is_some() && !ON_DEMAND;
                    let wanted_hub = orders.hub.clone().filter(|_| ON_DEMAND && options.tee);
                    if hub.as_ref().map(|(url, _)| url) != wanted_hub.as_ref() {
                        if let Some((_, poll)) = hub.take() {
                            poll.cancel();
                        }
                        heard_tx.send_replace(all_full);
                        if let Some(url) = wanted_hub.clone() {
                            info!(
                                hub = url,
                                "on-demand feeds: following the relay's order hub"
                            );
                            let poll = stop.child_token();
                            tokio::spawn(gate::follow_hub(
                                url.clone(),
                                enrolment.secret.clone(),
                                spread,
                                heard_tx.clone(),
                                hub_error.clone(),
                                poll.clone(),
                            ));
                            tokio::spawn(replay::send_clips(
                                replays.clone(),
                                url.clone(),
                                enrolment.secret.clone(),
                                options.ffmpeg.clone(),
                                heard.clone(),
                                poll.clone(),
                            ));
                            hub = Some((url, poll));
                        }
                    }
                    let gated = hub.is_some();
                    // The webcam: the first one found, asked for the feed's
                    // size unless it refused that.
                    let camera = found.first();
                    if camera.map(|c| &c.name) != feeds[0].camera.as_ref() {
                        feeds[0].plain = false;
                        feeds[0].quick_stops = 0;
                        feeds[0].camera = camera.map(|c| c.name.clone());
                    }
                    let cam_want = publish
                        .as_ref()
                        .zip(orders.cam_path.clone())
                        .zip(camera)
                        .map(|(((base, _), path), camera)| Want {
                            input: if feeds[0].plain {
                                camera.plain.clone()
                            } else {
                                camera.preferred.clone()
                            },
                            encode: orders.webcam,
                            base: base.clone(),
                            path,
                            thumb: orders
                                .thumb
                                .zip(orders.cam_thumb_path.clone())
                                .filter(|_| options.tee),
                            meter: false,
                            gated,
                        });
                    replays.set_on(orders.replays && gated && cam_want.is_some());
                    let screen_want = publish
                        .as_ref()
                        .zip(orders.screen_path.clone())
                        .zip(screen.ok())
                        .map(|(((base, _), path), input)| {
                            let thumb = orders
                                .thumb
                                .zip(orders.screen_thumb_path.clone())
                                .filter(|_| options.tee);
                            Want {
                                input,
                                encode: orders.screen,
                                base: base.clone(),
                                path,
                                meter: orders.activity && thumb.is_some() && options.meter,
                                gated: gated && thumb.is_some(),
                                thumb,
                            }
                        });
                    for (feed, want) in feeds.iter_mut().zip([cam_want, screen_want]) {
                        // The gate publishes with the latest token.
                        feed.target.send_replace(
                            want.as_ref()
                                .zip(token.as_ref())
                                .map(|(want, token)| publish_url(&want.base, &want.path, token)),
                        );
                        if feed.want != want {
                            feed.stop().await;
                            // A meter turned off keeps nothing of what it
                            // measured.
                            if !want.as_ref().is_some_and(|want| want.meter) {
                                feed.meter = Arc::new(Mutex::new(Meter::default()));
                            }
                            // New orders: what the meter was blamed for
                            // under the old ones counts no longer.
                            feed.blame = Blame::default();
                            feed.want = want;
                            feed.stops = 0;
                            feed.set_error(None);
                            feed.retry_at = now;
                            feed.copy = CopyRetry::default();
                        }
                    }
                    // A lost small copy comes back with its feed's ffmpeg,
                    // started again at once; studio asks only while the
                    // team is off air. After RESPAWN_TRIES the agent stops
                    // and reports the copy lost.
                    for feed in &mut feeds {
                        let asked = orders.respawn.iter().any(|kind| kind == feed.kind.key());
                        let gave_up = feed.copy.gave_up;
                        if feed.copy.restart(
                            asked,
                            feed.running(),
                            now.duration_since(feed.started),
                        ) {
                            info!(
                                feed = feed.kind.name(),
                                "its small copy was lost; starting the feed again"
                            );
                            feed.stop().await;
                            feed.retry_at = now;
                        } else if feed.copy.gave_up && !gave_up {
                            warn!(
                                feed = feed.kind.name(),
                                "its small copy is still lost after {RESPAWN_TRIES} restarts; \
                                 the feed carries on without it"
                            );
                        }
                    }
                    if let Some(idle) = &orders.idle {
                        info!(idle, "capturing nothing now");
                    }
                    let sending = feeds.iter().any(|feed| feed.want.is_some());
                    // What the orders ask for, not whether the meter runs
                    // this moment, so a meter dropped and retried tells
                    // nothing new.
                    let measuring = feeds
                        .iter()
                        .any(|feed| feed.want.as_ref().is_some_and(|want| want.meter));
                    let desktop = sending.then(|| options.devices.desktop()).flatten();
                    if let Some((desktop, what)) =
                        notice::next(told.as_ref(), sending, measuring, desktop.as_ref())
                    {
                        options.devices.tell(&desktop, what);
                        told = (what != Told::Stopped).then(|| Telling {
                            desktop,
                            measuring: what == Told::Measuring,
                        });
                    }
                }
                Beat::Unknown(why) => {
                    for feed in &mut feeds {
                        feed.stop().await;
                    }
                    tell_stopped(options.devices.as_ref(), told.take());
                    return Err(Refused(why).into());
                }
                // The relay still takes running feeds; they carry on.
                Beat::Failed => {}
            }
        }

        // Start what should run and does not, once its wait is over.
        for feed in &mut feeds {
            if feed.running() || now < feed.retry_at {
                continue;
            }
            let (Some(want), Some(token)) = (&feed.want, &token) else {
                continue;
            };
            let meter = feed.metering().then(|| feed.meter.clone());
            if !want.gated {
                feed.gate = None;
            } else if feed.gate.is_none() {
                let pick: fn(&Heard) -> bool = match feed.kind {
                    Kind::Cam => |heard| heard.cam,
                    Kind::Screen => |heard| heard.screen,
                };
                let lane = Lane {
                    ffmpeg: options.ffmpeg.clone(),
                    name: feed.kind.name(),
                    full: heard.clone(),
                    pick,
                    target: feed.target.subscribe(),
                    error: feed.error.clone(),
                    restarts: restarts.clone(),
                    replays: (feed.kind == Kind::Cam).then(|| replays.clone()),
                    waits: &RESTART_WAITS,
                };
                match Gate::open(lane).await {
                    Ok(gate) => feed.gate = Some(gate),
                    Err(e) => {
                        feed.set_error(Some(format!("opening the on-demand gate: {e}")));
                        feed.stops += 1;
                        feed.retry_at = now + restart_wait(feed.stops);
                        continue;
                    }
                }
            }
            match spawn(
                &options.ffmpeg,
                want,
                token,
                feed.gate.as_ref(),
                Said {
                    error: feed.error.clone(),
                    copy_failed: feed.copy_failed.clone(),
                    sent: feed.sent.clone(),
                },
                meter,
            ) {
                Ok(child) => {
                    info!(
                        feed = feed.kind.name(),
                        path = want.path,
                        "sending the feed"
                    );
                    feed.child = Some(child);
                    feed.started = now;
                }
                Err(e) => {
                    feed.set_error(Some(format!("{e:#}")));
                    feed.stops += 1;
                    feed.retry_at = now + restart_wait(feed.stops);
                }
            }
        }
    }
}

/// Tells the desktop told that capture is on, if any, that it ended.
fn tell_stopped(devices: &dyn Devices, told: Option<Telling>) {
    if let Some(told) = told {
        devices.tell(&told.desktop, Told::Stopped);
    }
}

enum Beat {
    Orders(Box<Orders>),
    /// Studio does not know this machine's secret.
    Unknown(String),
    Failed,
}

async fn beat(client: &reqwest::Client, url: &str, report: &Report) -> Beat {
    match client.post(url).json(report).send().await {
        Ok(res) if res.status().is_success() => match res.json::<Orders>().await {
            Ok(orders) => Beat::Orders(Box::new(orders)),
            Err(e) => {
                warn!("reading the orders: {}", e.without_url());
                Beat::Failed
            }
        },
        Ok(res) if res.status() == reqwest::StatusCode::FORBIDDEN => {
            let refusal: Refusal = res.json().await.unwrap_or_default();
            Beat::Unknown(format!(
                "the server no longer knows this machine ({}): {}. Enrol it again with a new code",
                refusal.code, refusal.message
            ))
        }
        Ok(res) => {
            warn!("the server answered {} to a beat", res.status());
            Beat::Failed
        }
        Err(e) => {
            warn!("reaching the server: {}", e.without_url());
            Beat::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_copy_is_tried_three_times_then_given_up() {
        let long = RESPAWN_AFTER;
        let mut copy = CopyRetry::default();
        // Not before the feed has run a minute, and only while it runs.
        assert!(!copy.restart(true, true, Duration::from_secs(10)));
        assert!(!copy.restart(true, false, long));
        for _ in 0..RESPAWN_TRIES {
            assert!(copy.restart(true, true, long));
        }
        assert!(!copy.restart(true, true, long));
        assert!(copy.gave_up);
        assert!(
            !copy.restart(true, true, long * 5),
            "given up stays given up"
        );
        // Studio stops asking (the copy came back, or the team went on
        // air): the tries start over.
        assert!(!copy.restart(false, true, long));
        assert_eq!(copy, CopyRetry::default());
        assert!(copy.restart(true, true, long));
    }

    const WEBCAM: Encode = Encode {
        width: 1280,
        height: 720,
        fps: 30,
        kbps: 1000,
        keyframe_secs: 2,
    };

    #[test]
    fn a_feed_is_low_delay_h264_on_one_thread_over_rtsp() {
        let args = output_args(
            &WEBCAM,
            "rtsp://agent:t@10.0.0.5:8554/c1/u2/cam",
            None,
            false,
        )
        .join(" ");
        for part in [
            "scale=1280:720:force_original_aspect_ratio=decrease",
            "fps=30",
            "-c:v libx264",
            "-tune zerolatency",
            "-bf 0",
            "-g 60 -keyint_min 60",
            "-b:v 1000k -maxrate 1000k",
            "-threads 1",
            "-f rtsp -rtsp_transport tcp rtsp://agent:t@10.0.0.5:8554/c1/u2/cam",
        ] {
            assert!(args.contains(part), "{part} in {args}");
        }
        assert!(args.contains("-an"));
    }

    #[test]
    fn a_feed_and_its_small_copy_come_from_one_capture_and_the_copy_may_fail_alone() {
        let small = Encode {
            width: 320,
            height: 180,
            fps: 2,
            kbps: 60,
            keyframe_secs: 1,
        };
        let args = output_args(
            &WEBCAM,
            "rtsp://agent:t@10.0.0.5:8554/c1/u2/cam",
            Some((&small, "rtsp://agent:t@10.0.0.5:8554/c1/u2/cam-thumb")),
            false,
        );
        let joined = args.join(" ");
        for part in [
            "[0:v]split=2[feed][thumb];[feed]fps=30,scale=1280:720",
            "[thumb]select='isnan(prev_selected_t)+gt(floor(t*2),floor(prev_selected_t*2))',scale=320:180:force_original_aspect_ratio=decrease,pad=320:180",
            "format=yuv420p[small]",
            "-map [main] -map [small]",
            "-g:v:0 60 -keyint_min:v:0 60 -b:v:0 1000k -maxrate:v:0 1000k -bufsize:v:0 1000k",
            "-g:v:1 2 -keyint_min:v:1 2 -b:v:1 60k -maxrate:v:1 60k -bufsize:v:1 60k",
            "-threads 1",
        ] {
            assert!(joined.contains(part), "{part} in {joined}");
        }
        assert_eq!(
            args[args.len() - 3..],
            [
                "-f".to_string(),
                "tee".to_string(),
                "[select=\\'v:0\\':f=rtsp:rtsp_transport=tcp]rtsp://agent:t@10.0.0.5:8554/c1/u2/cam|\
                 [select=\\'v:1\\':f=rtsp:rtsp_transport=tcp:onfail=ignore]\
                 rtsp://agent:t@10.0.0.5:8554/c1/u2/cam-thumb"
                    .to_string(),
            ]
        );
    }

    #[test]
    fn the_meter_rides_on_the_small_copy_and_is_absent_when_off() {
        let small = Encode {
            width: 320,
            height: 180,
            fps: 2,
            kbps: 60,
            keyframe_secs: 1,
        };
        let thumb = Some((&small, "rtsp://agent:t@10.0.0.5:8554/c1/u2/screen-thumb"));
        let url = "rtsp://agent:t@10.0.0.5:8554/c1/u2/screen";
        let off = output_args(&WEBCAM, url, thumb, false);
        let on = output_args(&WEBCAM, url, thumb, true);
        assert_eq!(
            off[1],
            "[0:v]split=2[feed][thumb];\
             [feed]fps=30,scale=1280:720:force_original_aspect_ratio=decrease,\
             pad=1280:720:(ow-iw)/2:(oh-ih)/2,format=yuv420p[main];\
             [thumb]select='isnan(prev_selected_t)+gt(floor(t*2),floor(prev_selected_t*2))',scale=320:180:force_original_aspect_ratio=decrease,\
             pad=320:180:(ow-iw)/2:(oh-ih)/2,format=yuv420p[small]",
            "off, the graph is the one shipped without a meter"
        );
        assert!(!off.join(" ").contains("signalstats"));
        assert_eq!(
            on[1],
            "[0:v]split=2[feed][thumb];\
             [feed]fps=30,scale=1280:720:force_original_aspect_ratio=decrease,\
             pad=1280:720:(ow-iw)/2:(oh-ih)/2,format=yuv420p[main];\
             [thumb]select='isnan(prev_selected_t)+gt(floor(t*2),floor(prev_selected_t*2))',scale=320:180:force_original_aspect_ratio=decrease,\
             pad=320:180:(ow-iw)/2:(oh-ih)/2,format=yuv420p,split=2[small][m];\
             [m]extractplanes=y,tblend=all_mode=difference,signalstats,\
             metadata=print:key=lavfi.signalstats.YAVG:file=pipe\\\\:1:direct=1,nullsink"
        );
        assert_eq!(off[2..], on[2..], "the rest is the same");
        assert_eq!(
            output_args(&WEBCAM, url, None, true),
            output_args(&WEBCAM, url, None, false),
            "no small copy, no meter"
        );
    }

    #[test]
    fn the_meter_needs_each_of_its_filters() {
        let all = " ... extractplanes     V->N       Extract planes\n T.. metadata          V->V       Manipulate\n .S. signalstats       V->V       Generate\n TSC tblend            V->V       Blend\n ... nullsink          V->|       Nothing\n";
        assert!(has_meter(all));
        let without = all.replace("signalstats", "showinfo");
        assert!(!has_meter(&without));
        assert!(!has_meter(""));
    }

    #[test]
    fn ffmpeg_needs_libx264_and_rtsp_output() {
        let encoders = " V....D libx264              libx264 H.264\n V..... h264_qsv  QSV\n";
        let muxers = " E rtp             RTP output\n E rtsp            RTSP output\n E tee             Multiple muxer tee\n";
        assert!(ffmpeg_lacks(encoders, muxers).is_empty());
        assert_eq!(
            ffmpeg_lacks(" V..... h264_qsv  QSV\n", " E rtp  RTP output\n"),
            vec!["the libx264 encoder", "RTSP output"]
        );
        assert!(has_tee(muxers));
        assert!(!has_tee(" E rtp  RTP output\n E rtsp  RTSP output\n"));
    }

    #[test]
    fn a_feed_signs_in_with_its_token_and_never_logs_it() {
        let url = publish_url("rtsp://10.0.0.5:8554/", "c1/u2/screen", "abc123");
        assert_eq!(url, "rtsp://agent:abc123@10.0.0.5:8554/c1/u2/screen");
        assert_eq!(
            redact(&format!("[rtsp @ 0x1] Could not open {url}: 401")),
            "[rtsp @ 0x1] Could not open rtsp://agent:…@10.0.0.5:8554/c1/u2/screen: 401"
        );
        assert_eq!(redact("no address here"), "no address here");
        assert_eq!(redact("agent: none"), "agent: none");
    }

    #[test]
    fn a_machine_is_told_apart_without_showing_its_id() {
        let one = hash_id("0123456789abcdef0123456789abcdef\n");
        assert_eq!(one.len(), 64);
        assert_eq!(one, hash_id("0123456789abcdef0123456789abcdef"));
        assert_ne!(one, hash_id("0123456789abcdef0123456789abcdee"));
        assert!(!one.contains("0123456789abcdef"));
        assert_eq!(hash_id("\n"), "");
    }

    #[test]
    fn a_feed_that_keeps_stopping_waits_longer_each_time() {
        assert_eq!(restart_wait(1), Duration::from_secs(1));
        assert_eq!(restart_wait(3), Duration::from_secs(5));
        assert_eq!(restart_wait(50), Duration::from_secs(30));
    }

    #[test]
    fn the_enrolment_is_kept_for_its_owner_alone() {
        let dir = std::env::temp_dir().join(format!("capture-state-{}", std::process::id()));
        assert_eq!(load(&dir).unwrap(), None);
        let enrolment = Enrolment {
            server: "http://10.0.0.2:3000".into(),
            contest_id: 7,
            secret: "s3cret".into(),
        };
        save(&dir, &enrolment).unwrap();
        assert_eq!(load(&dir).unwrap(), Some(enrolment));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(STATE_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn orders_read_what_studio_sends() {
        let orders: Orders = serde_json::from_value(serde_json::json!({
            "contest_id": 7,
            "hostname": "lab-01",
            "team": { "user_id": 3, "username": "t3", "display_name": "T" },
            "idle": null,
            "publish_base": "rtsp://10.0.0.5:8554",
            "publish_token": "tok",
            "cam_path": "c7/u3/cam",
            "screen_path": "c7/u3/screen",
            "webcam": { "width": 1280, "height": 720, "fps": 30, "kbps": 1000, "keyframe_secs": 2 },
            "screen": { "width": 1920, "height": 1080, "fps": 5, "kbps": 1500, "keyframe_secs": 2 },
            "replays": true,
            "now_ms": 1_700_000_000_000_i64,
            "beat_secs": 10
        }))
        .unwrap();
        assert_eq!(orders.webcam, WEBCAM);
        assert_eq!(orders.screen.fps, 5);
        assert_eq!(orders.publish_token.as_deref(), Some("tok"));
        // A studio that asks for no small copies sends none.
        assert_eq!(orders.thumb, None);
        assert_eq!(orders.cam_thumb_path, None);
    }

    /// The meter's lines reach the agent through its own spawn path while
    /// ffmpeg runs, not when it exits: a pipe that buffers would hold them
    /// until its buffer fills. On Windows the screen is the agent's own
    /// `gdigrab` input; elsewhere a generated picture stands in. The
    /// desktop it reads may be still, so only the form of each value is
    /// checked, never its level. Needs `FFMPEG` and `MEDIAMTX`.
    #[tokio::test]
    #[ignore = "needs ffmpeg and MediaMTX: FFMPEG=... MEDIAMTX=... cargo test -- --ignored"]
    async fn the_meter_reads_ffmpegs_lines_through_the_agents_pipe_as_they_come() {
        let ffmpeg = PathBuf::from(std::env::var_os("FFMPEG").expect("FFMPEG names ffmpeg"));
        let mediamtx =
            PathBuf::from(std::env::var_os("MEDIAMTX").expect("MEDIAMTX names MediaMTX"));
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .expect("a free port")
            .port();
        let dir = std::env::temp_dir().join(format!("broccoli-meter-pipe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("mediamtx.yml");
        std::fs::write(
            &config,
            format!(
                "logLevel: error\nrtspAddress: 127.0.0.1:{port}\nrtspTransports: [tcp]\n\
                 rtmp: no\nhls: no\nwebrtc: no\nsrt: no\napi: no\n\
                 authInternalUsers:\n- user: any\n  permissions:\n  - action: publish\n\
                 paths:\n  all_others:\n"
            ),
        )
        .unwrap();
        let mut relay = Command::new(&mediamtx)
            .arg(&config)
            .kill_on_drop(true)
            .spawn()
            .expect("MediaMTX starts");
        let started = Instant::now();
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "MediaMTX listens"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        let encode = Encode {
            width: 1280,
            height: 720,
            fps: 15,
            kbps: 1500,
            keyframe_secs: 2,
        };
        let small = Encode {
            width: 320,
            height: 180,
            fps: 2,
            kbps: 150,
            keyframe_secs: 2,
        };
        #[cfg(windows)]
        let input = {
            let devices = crate::devices::MachineDevices {
                ffmpeg: ffmpeg.clone(),
            };
            devices.screen(&encode).expect("the screen input")
        };
        #[cfg(not(windows))]
        let input = Input {
            args: ["-re", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=15"]
                .map(String::from)
                .to_vec(),
            env: Vec::new(),
        };
        let want = Want {
            input,
            encode,
            base: format!("rtsp://127.0.0.1:{port}"),
            path: "screen".into(),
            thumb: Some((small, "screen-small".into())),
            meter: true,
            gated: false,
        };
        let error = Arc::new(Mutex::new(None));
        let meter = Arc::new(Mutex::new(Meter::default()));
        let sent = Arc::new(Mutex::new(Sent::new(Instant::now())));
        let mut child = spawn(
            &ffmpeg,
            &want,
            "token",
            None,
            Said {
                error: error.clone(),
                copy_failed: Arc::new(AtomicBool::new(false)),
                sent: sent.clone(),
            },
            Some(meter.clone()),
        )
        .expect("ffmpeg starts");

        // Two frames a second: six lines in well under the time a buffered
        // pipe would hold them, and ffmpeg still running when they arrive.
        let started = Instant::now();
        let read = loop {
            let read = meter.lock().unwrap().read.clone();
            if read.len() >= 6 {
                break read;
            }
            if let Some(status) = child.try_wait().unwrap() {
                panic!(
                    "ffmpeg exited ({status}) after {} meter lines: {:?}",
                    read.len(),
                    error.lock().unwrap()
                );
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "six meter lines within 10 s while ffmpeg runs, got {}: {:?}",
                read.len(),
                error.lock().unwrap()
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        assert!(child.try_wait().unwrap().is_none(), "ffmpeg still runs");
        // Its progress on standard error counted the frames it sent, and
        // never stood as its error.
        assert!(
            sent.lock()
                .unwrap()
                .fps(Instant::now() + pace::WINDOW)
                .is_some(),
            "frame counts from ffmpeg's progress"
        );
        assert_eq!(*error.lock().unwrap(), None);
        let waited = started.elapsed();
        child.kill().await.unwrap();
        relay.kill().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        for (t, difference) in &read {
            assert!(t.is_finite() && *t >= 0.0, "a frame time {t} in {read:?}");
            assert!(
                difference.is_finite() && *difference >= 0.0,
                "a mean difference {difference} in {read:?}"
            );
        }
        assert!(
            read.windows(2).all(|pair| pair[1].0 > pair[0].0),
            "frame times go forward: {read:?}"
        );
        eprintln!("six meter lines after {waited:?}: {read:?}");
    }
}
