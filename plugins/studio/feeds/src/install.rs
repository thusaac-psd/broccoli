//! The relay and the capture agent as systemd services: started at boot,
//! restarted when they exit, with their secrets in files only root reads.
//! The setup page prints the one command that installs each.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

use crate::relay::{REFUSED_EXIT, REPLACED_EXIT};

/// Where the installed relays keep their keys.
pub const KEY_DIR: &str = "/etc/broccoli-feeds";
/// Where the installed relays write their MediaMTX configs.
pub const STATE_DIR: &str = "/var/lib/broccoli-feeds";
/// Where systemd reads the units.
pub const UNIT_DIR: &str = "/etc/systemd/system";

/// The service of contest `contest`'s relay.
pub fn service(contest: i32) -> String {
    format!("broccoli-feeds-c{contest}")
}

/// Contest `contest`'s relay key file.
pub fn key_file(contest: i32) -> PathBuf {
    Path::new(KEY_DIR).join(format!("c{contest}.key"))
}

/// The systemd unit that runs `exe relay run` for `contest` against
/// `server`, with MediaMTX at `mediamtx`.
pub fn unit(exe: &Path, mediamtx: &Path, server: &str, contest: i32) -> String {
    format!(
        "[Unit]\n\
         Description=Broccoli media relay for contest {contest}\n\
         Wants=network-online.target\n\
         After=network-online.target\n\
         \n\
         [Service]\n\
         ExecStart={exe} relay run --server {server} --contest {contest} \
         --key-file {key} --mediamtx {mediamtx} --dir {state}/c{contest}\n\
         Restart=always\n\
         RestartSec=2\n\
         RestartPreventExitStatus={REPLACED_EXIT} {REFUSED_EXIT}\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        exe = exe.display(),
        key = key_file(contest).display(),
        mediamtx = mediamtx.display(),
        state = STATE_DIR,
    )
}

/// Writes `key` to `path`, readable by its owner only.
fn write_key(path: &Path, key: &str) -> anyhow::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("writing {}", path.display()))?;
    writeln!(file, "{key}").with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

fn systemctl(args: &[&str]) -> anyhow::Result<()> {
    let status = Command::new("systemctl")
        .args(args)
        .status()
        .context("running systemctl")?;
    if !status.success() {
        bail!("systemctl {} failed ({status})", args.join(" "));
    }
    Ok(())
}

/// Installs and starts contest `contest`'s relay as a service, with `key`.
pub fn install(
    exe: &Path,
    mediamtx: &Path,
    server: &str,
    contest: i32,
    key: &str,
) -> anyhow::Result<()> {
    fs::create_dir_all(KEY_DIR)
        .with_context(|| format!("creating {KEY_DIR}; run the install with sudo"))?;
    write_key(&key_file(contest), key)?;
    let unit_file = Path::new(UNIT_DIR).join(format!("{}.service", service(contest)));
    fs::write(&unit_file, unit(exe, mediamtx, server, contest))
        .with_context(|| format!("writing {}", unit_file.display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", &service(contest)])?;
    Ok(())
}

/// Stops contest `contest`'s relay and removes its service and key.
pub fn uninstall(contest: i32) -> anyhow::Result<()> {
    let name = service(contest);
    // A service already gone is no error: the files go either way.
    let _ = systemctl(&["disable", "--now", &name]);
    for path in [
        Path::new(UNIT_DIR).join(format!("{name}.service")),
        key_file(contest),
    ] {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("removing {}", path.display())),
        }
    }
    systemctl(&["daemon-reload"])?;
    Ok(())
}

/// The capture agent's service; a machine runs one.
pub const CAPTURE_SERVICE: &str = "broccoli-capture";
/// Where the installed capture agent keeps its enrolment.
pub const CAPTURE_DIR: &str = "/var/lib/broccoli-capture";

/// The systemd unit that runs `exe capture run`, sending feeds with
/// `ffmpeg`. A machine staff forgot stops for good ([`REFUSED_EXIT`]).
pub fn capture_unit(exe: &Path, ffmpeg: &Path) -> String {
    format!(
        "[Unit]\n\
         Description=Broccoli capture agent: this machine's screen and webcam for the broadcast\n\
         Wants=network-online.target\n\
         After=network-online.target\n\
         \n\
         [Service]\n\
         ExecStart={exe} capture run --dir {CAPTURE_DIR} --ffmpeg {ffmpeg}\n\
         Restart=always\n\
         RestartSec=5\n\
         RestartPreventExitStatus={REFUSED_EXIT}\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        exe = exe.display(),
        ffmpeg = ffmpeg.display(),
    )
}

/// Installs and starts the capture agent as a service. The machine has
/// enrolled into [`CAPTURE_DIR`] first.
pub fn install_capture(exe: &Path, ffmpeg: &Path) -> anyhow::Result<()> {
    let unit_file = Path::new(UNIT_DIR).join(format!("{CAPTURE_SERVICE}.service"));
    fs::write(&unit_file, capture_unit(exe, ffmpeg))
        .with_context(|| format!("writing {}; run the install with sudo", unit_file.display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", CAPTURE_SERVICE])?;
    // A reinstall enrols again: the running agent restarts on the new one.
    systemctl(&["restart", CAPTURE_SERVICE])?;
    Ok(())
}

/// Stops the capture agent and removes its service and enrolment.
pub fn uninstall_capture() -> anyhow::Result<()> {
    let _ = systemctl(&["disable", "--now", CAPTURE_SERVICE]);
    let unit_file = Path::new(UNIT_DIR).join(format!("{CAPTURE_SERVICE}.service"));
    match fs::remove_file(&unit_file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("removing {}", unit_file.display())),
    }
    match fs::remove_dir_all(CAPTURE_DIR) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("removing {CAPTURE_DIR}")),
    }
    systemctl(&["daemon-reload"])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_restarts_the_relay_unless_another_took_over() {
        let unit = unit(
            Path::new("/opt/broccoli/tools/studio/broccoli-feeds"),
            Path::new("/opt/broccoli/tools/studio/mediamtx"),
            "http://10.0.0.2:3000",
            7,
        );
        assert!(unit.contains(
            "ExecStart=/opt/broccoli/tools/studio/broccoli-feeds relay run \
             --server http://10.0.0.2:3000 --contest 7 \
             --key-file /etc/broccoli-feeds/c7.key \
             --mediamtx /opt/broccoli/tools/studio/mediamtx \
             --dir /var/lib/broccoli-feeds/c7\n"
        ));
        assert!(unit.contains("Restart=always\n"));
        assert!(unit.contains("RestartPreventExitStatus=3 4\n"));
        assert!(unit.contains("WantedBy=multi-user.target\n"));
        assert!(!unit.contains("bk_"), "the key stays in its file");
        assert_eq!(service(7), "broccoli-feeds-c7");
    }

    #[test]
    fn the_capture_unit_restarts_the_agent_unless_staff_forgot_the_machine() {
        let unit = capture_unit(
            Path::new("/opt/broccoli/broccoli-feeds"),
            Path::new("/usr/bin/ffmpeg"),
        );
        assert!(unit.contains(
            "ExecStart=/opt/broccoli/broccoli-feeds capture run \
             --dir /var/lib/broccoli-capture --ffmpeg /usr/bin/ffmpeg\n"
        ));
        assert!(unit.contains("Restart=always\n"));
        assert!(unit.contains("RestartPreventExitStatus=4\n"));
    }

    #[test]
    fn the_key_file_is_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("broccoli-feeds-key-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("c7.key");
        write_key(&path, "bk_secret").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read_to_string(&path).unwrap(), "bk_secret\n");
        fs::remove_dir_all(dir).unwrap();
    }
}
