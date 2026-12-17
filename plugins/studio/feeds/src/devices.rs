//! What a capture agent captures on this machine: its screen and its
//! webcams, each as the input arguments the machine's own ffmpeg reads.
//!
//! Linux reads the screen of the desktop session with `x11grab` and webcams
//! with `v4l2`; Windows uses `gdigrab` and `dshow`. The agent runs as a
//! service, so on Linux it finds the desktop's display and X authority in
//! the environment of the session's own processes.

use std::path::{Path, PathBuf};

use crate::capture::Encode;
use crate::notice::Told;

/// An input ffmpeg reads: its arguments, up to and including `-i`, and
/// the environment it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl Input {
    fn new(args: &[&str]) -> Self {
        Self {
            args: args.iter().map(|a| a.to_string()).collect(),
            env: Vec::new(),
        }
    }
}

/// A webcam, by the name the system gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    pub name: String,
    /// Asks for the size and rate the feed sends, compressed where the
    /// camera offers it.
    pub preferred: Input,
    /// Takes whatever the camera gives, for one that refuses the request.
    pub plain: Input,
}

/// Where the agent finds its inputs. The machine's own are
/// [`MachineDevices`]; a test supplies generated ones.
pub trait Devices: Send + Sync {
    /// The screen, or why it cannot be captured now.
    fn screen(&self, encode: &Encode) -> Result<Input, String>;
    /// The webcams found now, the one to capture first.
    fn cameras(&self, encode: &Encode) -> Vec<Camera>;
    /// The desktop whose screen is captured, so its user can be told
    /// capture is on; none where the machine cannot say.
    fn desktop(&self) -> Option<Desktop> {
        None
    }
    /// Tells the user of `desktop` that capture began or ended
    /// ([`crate::notice`]).
    fn tell(&self, _desktop: &Desktop, _told: Told) {}
}

/// This machine's screen and webcams.
pub struct MachineDevices {
    /// The ffmpeg that lists Windows' webcams.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub ffmpeg: PathBuf,
}

impl Devices for MachineDevices {
    fn screen(&self, encode: &Encode) -> Result<Input, String> {
        screen(encode)
    }

    fn cameras(&self, encode: &Encode) -> Vec<Camera> {
        cameras(self, encode)
    }

    #[cfg(target_os = "linux")]
    fn desktop(&self) -> Option<Desktop> {
        seat().ok()
    }

    #[cfg(windows)]
    fn desktop(&self) -> Option<Desktop> {
        windows_session().map(|session| Desktop {
            display: format!("session {session}"),
            xauthority: None,
            uid: session,
        })
    }

    #[cfg(any(target_os = "linux", windows))]
    fn tell(&self, desktop: &Desktop, told: Told) {
        crate::notice::show(desktop, told);
    }
}

/// The Windows session the agent runs in, whose desktop it captures: the
/// signed-in user's, or 0 for a service's, which has none.
#[cfg(windows)]
fn windows_session() -> Option<u32> {
    unsafe extern "system" {
        fn ProcessIdToSessionId(process: u32, session: *mut u32) -> i32;
    }
    let mut session = 0u32;
    // SAFETY: `session` is a valid place for the call to write one u32.
    let found = unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    (found != 0).then_some(session)
}

/// The desktop on this machine's seat, or why there is none to capture.
#[cfg(target_os = "linux")]
fn seat() -> Result<Desktop, String> {
    match linux::seat_sessions() {
        Some(seats) => seat_desktop(&seats, &linux::sessions()),
        None => desktop(linux::sessions()),
    }
}

#[cfg(target_os = "linux")]
fn screen(encode: &Encode) -> Result<Input, String> {
    let session = seat()?;
    let mut input = Input::new(&[
        "-f",
        "x11grab",
        "-framerate",
        &encode.fps.to_string(),
        "-draw_mouse",
        "1",
        "-i",
        &session.display,
    ]);
    input.env.push(("DISPLAY".into(), session.display));
    if let Some(xauthority) = session.xauthority {
        input.env.push(("XAUTHORITY".into(), xauthority));
    }
    Ok(input)
}

#[cfg(windows)]
fn screen(encode: &Encode) -> Result<Input, String> {
    Ok(Input::new(&[
        "-f",
        "gdigrab",
        "-framerate",
        &encode.fps.to_string(),
        "-draw_mouse",
        "1",
        "-i",
        "desktop",
    ]))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn screen(_encode: &Encode) -> Result<Input, String> {
    Err("screen capture runs on Linux and Windows".into())
}

#[cfg(target_os = "linux")]
fn cameras(_devices: &MachineDevices, encode: &Encode) -> Vec<Camera> {
    linux::video_devices(Path::new("/sys/class/video4linux"))
        .into_iter()
        .map(|(name, device)| v4l2_camera(name, &device, encode))
        .collect()
}

#[cfg(windows)]
fn cameras(devices: &MachineDevices, encode: &Encode) -> Vec<Camera> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let listed = std::process::Command::new(&devices.ffmpeg)
        .args([
            "-hide_banner",
            "-list_devices",
            "true",
            "-f",
            "dshow",
            "-i",
            "dummy",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let Ok(listed) = listed else {
        return Vec::new();
    };
    dshow_cameras(&String::from_utf8_lossy(&listed.stderr))
        .into_iter()
        .map(|name| dshow_camera(name, encode))
        .collect()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn cameras(_devices: &MachineDevices, _encode: &Encode) -> Vec<Camera> {
    Vec::new()
}

/// A V4L2 webcam at `device`, asked for MJPEG at the feed's size and rate.
pub fn v4l2_camera(name: String, device: &Path, encode: &Encode) -> Camera {
    let device = device.display().to_string();
    Camera {
        name,
        preferred: Input::new(&[
            "-f",
            "v4l2",
            "-input_format",
            "mjpeg",
            "-framerate",
            &encode.fps.to_string(),
            "-video_size",
            &format!("{}x{}", encode.width, encode.height),
            "-i",
            &device,
        ]),
        plain: Input::new(&["-f", "v4l2", "-i", &device]),
    }
}

/// A DirectShow webcam called `name`, asked for the feed's size and rate.
pub fn dshow_camera(name: String, encode: &Encode) -> Camera {
    let source = format!("video={name}");
    Camera {
        preferred: Input::new(&[
            "-f",
            "dshow",
            "-rtbufsize",
            "64M",
            "-framerate",
            &encode.fps.to_string(),
            "-video_size",
            &format!("{}x{}", encode.width, encode.height),
            "-i",
            &source,
        ]),
        plain: Input::new(&["-f", "dshow", "-rtbufsize", "64M", "-i", &source]),
        name,
    }
}

/// The video devices ffmpeg's DirectShow listing names, in its order. Newer
/// ffmpeg marks each `"Name" (video)`; older ones list them under a
/// "DirectShow video devices" heading, each followed by its alternative
/// name, which is skipped.
pub fn dshow_cameras(listing: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_video = false;
    for line in listing.lines() {
        let text = line.split_once("] ").map_or(line, |(_, rest)| rest).trim();
        if text.starts_with("DirectShow video devices") {
            in_video = true;
            continue;
        }
        if text.starts_with("DirectShow audio devices") {
            in_video = false;
            continue;
        }
        if text.starts_with("Alternative name") {
            continue;
        }
        let Some(quoted) = text.strip_prefix('"') else {
            continue;
        };
        let Some((name, rest)) = quoted.split_once('"') else {
            continue;
        };
        let rest = rest.trim();
        let video = rest == "(video)" || (rest.is_empty() && in_video);
        if video && !name.is_empty() && !found.iter().any(|n| n == name) {
            found.push(name.to_string());
        }
    }
    found
}

/// A process's view of the desktop it runs in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Session {
    pub uid: u32,
    pub display: Option<String>,
    pub xauthority: Option<String>,
    pub home: Option<String>,
    /// It runs under Wayland, whose screen `x11grab` cannot read.
    pub wayland: bool,
}

/// The X display to capture, with the authority that opens it and the user
/// whose desktop it is. On Windows, the agent's own session: `uid` is the
/// session's number and `display` names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Desktop {
    pub display: String,
    pub xauthority: Option<String>,
    pub uid: u32,
}

/// The first user's uid; a lower one is the system's, such as the login
/// screen's.
const FIRST_USER_UID: u32 = 1000;

/// The desktop to capture on a machine without logind, from the sessions
/// its processes show: a signed-in user's X display, else the login
/// screen's. A user's Wayland desktop is refused with what to do, since it
/// cannot be read.
pub fn desktop(sessions: Vec<Session>) -> Result<Desktop, String> {
    let user = |s: &&Session| s.uid >= FIRST_USER_UID;
    if sessions.iter().filter(user).any(|s| s.wayland) {
        return Err(WAYLAND.into());
    }
    let pick = sessions
        .iter()
        .filter(|s| s.display.is_some())
        .max_by_key(|s| (s.uid >= FIRST_USER_UID, s.xauthority.is_some()))
        .ok_or_else(|| "no desktop is running yet".to_string())?;
    let xauthority = pick.xauthority.clone().or_else(|| {
        pick.home
            .as_ref()
            .map(|home| format!("{home}/.Xauthority"))
            .filter(|path| Path::new(path).is_file())
    });
    Ok(Desktop {
        display: pick.display.clone().unwrap_or_default(),
        xauthority,
        uid: pick.uid,
    })
}

/// A login session as logind records it in `/run/systemd/sessions`: files
/// only root writes, so a contestant cannot fake one the way they can fake
/// a process's environment or start a display server of their own.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeatSession {
    pub uid: u32,
    /// `x11`, `wayland`, `tty` and so on.
    pub kind: String,
    /// `user`, or `greeter` for the login screen.
    pub class: String,
    pub seat: Option<String>,
    pub display: Option<String>,
    pub active: bool,
}

/// One logind session file's fields.
pub fn seat_session_of(text: &str) -> SeatSession {
    let mut session = SeatSession::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "UID" => session.uid = value.parse().unwrap_or(0),
            "TYPE" => session.kind = value.to_string(),
            "CLASS" => session.class = value.to_string(),
            "SEAT" if !value.is_empty() => session.seat = Some(value.to_string()),
            "DISPLAY" if !value.is_empty() => session.display = Some(value.to_string()),
            "ACTIVE" => session.active = value == "1",
            _ => {}
        }
    }
    session
}

/// The machine's own seat: its screen, keyboard and mouse.
const SEAT: &str = "seat0";

/// The desktop to capture: the active session on the machine's own seat,
/// as logind records it, the signed-in user's over the login screen's.
/// A display any process names is never trusted alone, since a contestant
/// can start an X server of their own; `processes` only lend the
/// authority file of the chosen session's user.
pub fn seat_desktop(seats: &[SeatSession], processes: &[Session]) -> Result<Desktop, String> {
    let pick = seats
        .iter()
        .filter(|s| s.active && s.seat.as_deref() == Some(SEAT))
        .max_by_key(|s| s.class == "user")
        .ok_or_else(|| "no desktop is running yet".to_string())?;
    if pick.kind == "wayland" {
        return Err(WAYLAND.into());
    }
    let Some(display) = pick.display.clone() else {
        return Err(format!(
            "the desktop on {SEAT} is a {} session, not Xorg: sign in to an Xorg session",
            pick.kind
        ));
    };
    let own = || processes.iter().filter(|p| p.uid == pick.uid);
    let xauthority = own()
        .filter(|p| p.display.as_deref() == Some(display.as_str()))
        .find_map(|p| p.xauthority.clone())
        .or_else(|| {
            own()
                .find_map(|p| p.home.as_ref())
                .map(|home| format!("{home}/.Xauthority"))
                .filter(|path| Path::new(path).is_file())
        });
    Ok(Desktop {
        display,
        xauthority,
        uid: pick.uid,
    })
}

/// Why a Wayland desktop is not captured, and what to do.
pub const WAYLAND: &str =
    "the desktop runs on Wayland, which hides the screen: sign in to an Xorg session";

/// One process's session, from its environment (`environ`, NUL-separated).
pub fn session_of(uid: u32, environ: &[u8]) -> Session {
    let mut session = Session {
        uid,
        ..Session::default()
    };
    for entry in environ.split(|b| *b == 0) {
        let entry = String::from_utf8_lossy(entry);
        let Some((key, value)) = entry.split_once('=') else {
            continue;
        };
        match key {
            "DISPLAY" if !value.is_empty() => session.display = Some(value.to_string()),
            "XAUTHORITY" if !value.is_empty() => session.xauthority = Some(value.to_string()),
            "HOME" if !value.is_empty() => session.home = Some(value.to_string()),
            "WAYLAND_DISPLAY" if !value.is_empty() => session.wayland = true,
            "XDG_SESSION_TYPE" if value == "wayland" => session.wayland = true,
            _ => {}
        }
    }
    session
}

#[cfg(target_os = "linux")]
mod linux {
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    use super::{SeatSession, Session, seat_session_of, session_of};

    /// The login sessions logind records; none when the machine has no
    /// logind.
    pub fn seat_sessions() -> Option<Vec<SeatSession>> {
        let entries = std::fs::read_dir("/run/systemd/sessions").ok()?;
        Some(
            entries
                .flatten()
                .filter(|e| !e.file_name().to_string_lossy().contains('.'))
                .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                .map(|text| seat_session_of(&text))
                .collect(),
        )
    }

    /// The session of every process that shows a desktop, read from
    /// `/proc` (all of them when the agent runs as root, as its service
    /// does; else the agent's own user's).
    pub fn sessions() -> Vec<Session> {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let Ok(environ) = std::fs::read(entry.path().join("environ")) else {
                continue;
            };
            let session = session_of(meta.uid(), &environ);
            if session.display.is_some() || session.wayland {
                found.push(session);
            }
        }
        found
    }

    /// Every V4L2 capture device under `class` (`/sys/class/video4linux`),
    /// by name, in device order. A camera's extra nodes, such as its
    /// metadata node, have an index above 0 and are skipped.
    pub fn video_devices(class: &Path) -> Vec<(String, PathBuf)> {
        let Ok(entries) = std::fs::read_dir(class) else {
            return Vec::new();
        };
        let mut found: Vec<(u32, String, PathBuf)> = Vec::new();
        for entry in entries.flatten() {
            let node = entry.file_name().to_string_lossy().to_string();
            let Some(number) = node.strip_prefix("video").and_then(|n| n.parse().ok()) else {
                continue;
            };
            let read = |file: &str| {
                std::fs::read_to_string(entry.path().join(file))
                    .map(|text| text.trim().to_string())
                    .ok()
            };
            if read("index").is_some_and(|index| index != "0") {
                continue;
            }
            let name = read("name")
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| node.clone());
            found.push((number, name, Path::new("/dev").join(&node)));
        }
        found.sort_by_key(|(number, _, _)| *number);
        found
            .into_iter()
            .map(|(_, name, path)| (name, path))
            .collect()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_cameras_extra_nodes_are_skipped() {
            let class = std::env::temp_dir().join(format!("v4l-{}", std::process::id()));
            for (node, name, index) in [
                ("video2", "USB Camera", "0"),
                ("video3", "USB Camera", "1"),
                ("video0", "Integrated Webcam", "0"),
                ("video1", "Integrated Webcam", "1"),
            ] {
                let dir = class.join(node);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("name"), format!("{name}\n")).unwrap();
                std::fs::write(dir.join("index"), format!("{index}\n")).unwrap();
            }
            assert_eq!(
                video_devices(&class),
                vec![
                    (
                        "Integrated Webcam".to_string(),
                        PathBuf::from("/dev/video0")
                    ),
                    ("USB Camera".to_string(), PathBuf::from("/dev/video2")),
                ]
            );
            std::fs::remove_dir_all(class).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dshow_lists_video_devices_in_either_format() {
        let newer = "[dshow @ 0000020] \"Integrated Camera\" (video)\n\
                     [dshow @ 0000020]   Alternative name \"@device_pnp_\\\\?\\usb#vid\"\n\
                     [dshow @ 0000020] \"Microphone Array\" (audio)\n\
                     [dshow @ 0000020] \"OBS Virtual Camera\" (none)\n\
                     [dshow @ 0000020] \"USB 2.0 Camera\" (video)\n";
        assert_eq!(
            dshow_cameras(newer),
            vec![
                "Integrated Camera".to_string(),
                "USB 2.0 Camera".to_string()
            ]
        );
        let older = "[dshow @ 01] DirectShow video devices (some may be both video and audio devices)\n\
                     [dshow @ 01]  \"HD Webcam\"\n\
                     [dshow @ 01]     Alternative name \"@device_pnp_x\"\n\
                     [dshow @ 01] DirectShow audio devices\n\
                     [dshow @ 01]  \"Microphone\"\n";
        assert_eq!(dshow_cameras(older), vec!["HD Webcam".to_string()]);
    }

    fn session(uid: u32, display: Option<&str>, xauthority: Option<&str>) -> Session {
        Session {
            uid,
            display: display.map(String::from),
            xauthority: xauthority.map(String::from),
            ..Session::default()
        }
    }

    #[test]
    fn the_signed_in_users_display_wins_over_the_login_screens() {
        let picked = desktop(vec![
            session(120, Some(":0"), Some("/run/gdm/auth")),
            session(1001, Some(":1"), Some("/run/user/1001/xauth")),
            session(1001, Some(":1"), None),
        ])
        .unwrap();
        assert_eq!(
            picked,
            Desktop {
                display: ":1".into(),
                xauthority: Some("/run/user/1001/xauth".into()),
                uid: 1001,
            }
        );
        // Before anyone signs in, the login screen is what shows.
        let picked = desktop(vec![session(120, Some(":0"), Some("/run/gdm/auth"))]).unwrap();
        assert_eq!(picked.display, ":0");
        assert!(desktop(Vec::new()).is_err());
    }

    fn seat(uid: u32, class: &str, kind: &str, display: Option<&str>) -> SeatSession {
        SeatSession {
            uid,
            kind: kind.into(),
            class: class.into(),
            seat: Some("seat0".into()),
            display: display.map(String::from),
            active: true,
        }
    }

    #[test]
    fn the_seats_own_session_wins_over_any_display_a_process_names() {
        // The contestant (uid 1001) runs a second X server on :5; logind
        // records their real session on :0.
        let processes = vec![
            session(1001, Some(":5"), Some("/tmp/fake")),
            session(1001, Some(":0"), Some("/run/user/1001/gdm/Xauthority")),
        ];
        let greeter = seat(120, "greeter", "x11", Some(":1"));
        let mut idle = seat(1002, "user", "x11", Some(":2"));
        idle.active = false;
        let mut remote = seat(1003, "user", "x11", Some(":9"));
        remote.seat = None;
        let picked = seat_desktop(
            &[
                greeter.clone(),
                idle,
                remote,
                seat(1001, "user", "x11", Some(":0")),
            ],
            &processes,
        )
        .unwrap();
        assert_eq!(
            picked,
            Desktop {
                display: ":0".into(),
                xauthority: Some("/run/user/1001/gdm/Xauthority".into()),
                uid: 1001,
            }
        );
        // Before anyone signs in, the login screen shows.
        assert_eq!(seat_desktop(&[greeter], &[]).unwrap().display, ":1");
        assert!(seat_desktop(&[], &processes).is_err());
        let error = seat_desktop(&[seat(1001, "user", "wayland", None)], &[]).unwrap_err();
        assert!(error.contains("Xorg"), "{error}");
    }

    #[test]
    fn a_logind_session_file_is_read() {
        let text = "# This is private data. Do not parse.\nUID=1001\nUSER=team7\nACTIVE=1\n\
                    IS_DISPLAY=1\nSTATE=active\nTYPE=x11\nCLASS=user\nSEAT=seat0\nDISPLAY=:0\n";
        assert_eq!(seat_session_of(text), seat(1001, "user", "x11", Some(":0")));
    }

    #[test]
    fn a_wayland_desktop_is_refused_with_what_to_do() {
        let mut wayland = session(1001, Some(":0"), None);
        wayland.wayland = true;
        let error = desktop(vec![wayland]).unwrap_err();
        assert!(error.contains("Xorg"), "{error}");
    }

    #[test]
    fn a_session_is_read_from_a_processs_environment() {
        let environ = b"HOME=/home/team7\0DISPLAY=:0\0XAUTHORITY=/run/user/1001/gdm/Xauthority\0XDG_SESSION_TYPE=x11\0";
        let session = session_of(1001, environ);
        assert_eq!(session.display.as_deref(), Some(":0"));
        assert_eq!(
            session.xauthority.as_deref(),
            Some("/run/user/1001/gdm/Xauthority")
        );
        assert_eq!(session.home.as_deref(), Some("/home/team7"));
        assert!(!session.wayland);
        assert!(session_of(1001, b"WAYLAND_DISPLAY=wayland-0\0").wayland);
    }

    #[test]
    fn a_webcam_is_asked_for_the_feeds_size_with_a_plain_fallback() {
        let encode = Encode {
            width: 1280,
            height: 720,
            fps: 30,
            kbps: 1000,
            keyframe_secs: 2,
        };
        let camera = v4l2_camera("Cam".into(), Path::new("/dev/video0"), &encode);
        assert_eq!(
            camera.preferred.args.join(" "),
            "-f v4l2 -input_format mjpeg -framerate 30 -video_size 1280x720 -i /dev/video0"
        );
        assert_eq!(camera.plain.args.join(" "), "-f v4l2 -i /dev/video0");
        let camera = dshow_camera("USB 2.0 Camera".into(), &encode);
        assert_eq!(
            camera.plain.args,
            [
                "-f",
                "dshow",
                "-rtbufsize",
                "64M",
                "-i",
                "video=USB 2.0 Camera"
            ]
        );
    }
}
