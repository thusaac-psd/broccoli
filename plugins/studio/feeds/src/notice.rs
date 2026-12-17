//! The notice a contestant sees on their own desktop while the capture
//! agent sends their screen and webcam: one when capture begins, which
//! stays until they close it, and one when it ends. It is shown again when
//! another user signs in at the seat.
//!
//! On Linux the agent, a root service, runs `notify-send` as the desktop's
//! user, on that user's session bus. A machine without `notify-send` (the
//! `libnotify-bin` package) shows nothing, and the agent logs why.
//!
//! On Windows the agent runs in the signed-in user's own session, the only
//! one whose screen it can capture, so it shows the notice itself: a
//! message box on top of every window, which stays until the contestant
//! closes it. Run in session 0, as a service is, it has no desktop to show
//! one on, and logs that.

use crate::devices::Desktop;

/// What the contestant is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// Their screen and webcam are being sent.
    Capturing,
    /// They no longer are.
    Stopped,
}

/// The notice's title.
pub const TITLE: &str = "Broccoli";

/// The notice's text, in English and Chinese, since the agent does not know
/// the contestant's language.
pub fn text(told: Told) -> &'static str {
    match told {
        Told::Capturing => {
            "Your screen and webcam are being sent to the contest's broadcast and recordings.\n\
             你的屏幕和摄像头画面正在发送给比赛直播和录像。"
        }
        Told::Stopped => {
            "Your screen and webcam are no longer being sent.\n\
             你的屏幕和摄像头画面已停止发送。"
        }
    }
}

/// `notify-send`'s arguments for `told`. The capture notice is critical, so
/// the desktop keeps it on screen until the contestant closes it.
pub fn notify_args(told: Told) -> Vec<String> {
    let urgency = match told {
        Told::Capturing => "critical",
        Told::Stopped => "normal",
    };
    vec![
        format!("--app-name={TITLE}"),
        format!("--urgency={urgency}"),
        "--icon=camera-web".into(),
        TITLE.into(),
        text(told).into(),
    ]
}

/// Whom to tell what, given the desktop last told that capture is on
/// (`told`), whether the agent sends any feed now (`sending`) and the
/// seat's desktop now (`desktop`). A desktop is the same while its user and
/// display are.
pub fn next(
    told: Option<&Desktop>,
    sending: bool,
    desktop: Option<&Desktop>,
) -> Option<(Desktop, Told)> {
    let same = |a: &Desktop, b: &Desktop| a.uid == b.uid && a.display == b.display;
    match (sending, told, desktop) {
        (true, told, Some(now)) if told.is_none_or(|told| !same(told, now)) => {
            Some((now.clone(), Told::Capturing))
        }
        (false, Some(told), _) => Some((told.clone(), Told::Stopped)),
        _ => None,
    }
}

/// Where `notify-send` is, by an absolute path: the agent runs as root and
/// never looks a program up on a path.
#[cfg(target_os = "linux")]
const NOTIFY_SEND: &str = "/usr/bin/notify-send";

/// How long `notify-send` may run before the agent stops it.
#[cfg(target_os = "linux")]
const NOTIFY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Shows `told` on `desktop`, as its user, and does not wait for it.
///
/// The agent is a root service, so the program runs with the user's uid and
/// group and no other groups (the standard library drops root's when it
/// sets the uid), in `/`, with an environment of only what it needs: the
/// display and authority logind and the user's own processes name, and the
/// user's session bus. Its arguments are the agent's own fixed text; nothing
/// from studio reaches the command. It is stopped after ten seconds.
#[cfg(target_os = "linux")]
pub fn show(desktop: &Desktop, told: Told) {
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    use tracing::warn;

    if desktop.uid == 0 {
        return;
    }
    // The user's runtime directory holds their session bus; it is theirs,
    // and its group is the user's own.
    let run = format!("/run/user/{}", desktop.uid);
    let meta = match std::fs::metadata(&run) {
        Ok(meta) if meta.uid() == desktop.uid => meta,
        _ => {
            warn!(
                uid = desktop.uid,
                "the desktop's user has no session bus to show the capture notice on"
            );
            return;
        }
    };
    let mut command = Command::new(NOTIFY_SEND);
    command
        .args(notify_args(told))
        .env_clear()
        .env("DISPLAY", &desktop.display)
        .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={run}/bus"))
        .current_dir("/")
        .uid(desktop.uid)
        .gid(meta.gid())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(xauthority) = &desktop.xauthority {
        command.env("XAUTHORITY", xauthority);
    }
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let started = Instant::now();
                while let Ok(None) = child.try_wait() {
                    if started.elapsed() >= NOTIFY_TIMEOUT {
                        warn!("notify-send did not finish; stopping it");
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            });
        }
        Err(e) => warn!("could not show the capture notice (install libnotify-bin): {e}"),
    }
}

/// The message box's style: an OK button and the information icon, on top
/// of every window and brought to the front, so a full-screen editor does
/// not hide it.
#[cfg(windows)]
const MESSAGE_BOX_STYLE: u32 = {
    const MB_OK: u32 = 0x0000_0000;
    const MB_ICONINFORMATION: u32 = 0x0000_0040;
    const MB_SYSTEMMODAL: u32 = 0x0000_1000;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;
    const MB_TOPMOST: u32 = 0x0004_0000;
    MB_OK | MB_ICONINFORMATION | MB_SYSTEMMODAL | MB_SETFOREGROUND | MB_TOPMOST
};

/// `text` as Windows' wide strings take it, ending in a nul.
#[cfg(any(windows, test))]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Shows `told` on `desktop`, the agent's own session, and does not wait
/// for the contestant to close it.
///
/// The box is the agent's own window, with its fixed text: no program is
/// started and nothing from studio reaches it. It runs on a thread of its
/// own, which ends when the box is closed.
#[cfg(windows)]
pub fn show(desktop: &Desktop, told: Told) {
    use tracing::warn;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(
            hwnd: *mut core::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }

    if desktop.uid == 0 {
        warn!(
            "the agent runs in session 0, as a service, which has no desktop to show the capture notice on; run it in the contestant's session"
        );
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("capture notice".into())
        .spawn(move || {
            let body = wide(text(told));
            let title = wide(TITLE);
            // SAFETY: both strings are nul-terminated and outlive the call,
            // and a null owner window is allowed.
            let shown = unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    body.as_ptr(),
                    title.as_ptr(),
                    MESSAGE_BOX_STYLE,
                )
            };
            if shown == 0 {
                warn!(
                    "could not show the capture notice: {}",
                    std::io::Error::last_os_error()
                );
            }
        });
    if let Err(e) = spawned {
        warn!("could not show the capture notice: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop(uid: u32, display: &str) -> Desktop {
        Desktop {
            display: display.into(),
            xauthority: None,
            uid,
        }
    }

    #[test]
    fn the_contestant_is_told_once_when_capture_begins_and_once_when_it_ends() {
        let seat = desktop(1001, ":0");
        assert_eq!(
            next(None, true, Some(&seat)),
            Some((seat.clone(), Told::Capturing))
        );
        // Told already: a new authority file is the same desktop.
        let mut moved = seat.clone();
        moved.xauthority = Some("/run/user/1001/gdm/Xauthority".into());
        assert_eq!(next(Some(&seat), true, Some(&moved)), None);
        // Capture ends: the desktop told is told it ended, even after its
        // user signed out.
        assert_eq!(
            next(Some(&seat), false, None),
            Some((seat.clone(), Told::Stopped))
        );
        assert_eq!(next(None, false, Some(&seat)), None);
    }

    #[test]
    fn another_user_signing_in_at_the_seat_is_told_too() {
        let first = desktop(1001, ":0");
        let second = desktop(1002, ":0");
        assert_eq!(
            next(Some(&first), true, Some(&second)),
            Some((second, Told::Capturing))
        );
        // No desktop to tell, such as on Wayland: nothing changes.
        assert_eq!(next(Some(&first), true, None), None);
    }

    #[test]
    fn the_capture_notice_stays_until_closed() {
        let args = notify_args(Told::Capturing);
        assert!(args.contains(&"--urgency=critical".to_string()));
        assert_eq!(args.last().map(String::as_str), Some(text(Told::Capturing)));
        assert!(notify_args(Told::Stopped).contains(&"--urgency=normal".to_string()));
    }

    #[test]
    fn the_windows_notice_text_ends_in_a_nul_and_keeps_its_chinese() {
        let body = wide(text(Told::Capturing));
        assert_eq!(body.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&body[..body.len() - 1]).unwrap(),
            text(Told::Capturing)
        );
    }
}
