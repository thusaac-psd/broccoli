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
         --key-file {key} --director-key-file {director} --mediamtx {mediamtx} \
         --dir {state}/c{contest}\n\
         Restart=always\n\
         RestartSec=2\n\
         RestartPreventExitStatus={REPLACED_EXIT} {REFUSED_EXIT}\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        exe = exe.display(),
        key = key_file(contest).display(),
        director = director_key_file(contest).display(),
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

/// Contest `contest`'s director key file. The relay runs the director
/// while this file holds a key; the director's own service reads it too.
pub fn director_key_file(contest: i32) -> PathBuf {
    Path::new(KEY_DIR).join(format!("director-c{contest}.key"))
}

/// The service of contest `contest`'s director, where no relay runs it.
pub fn director_service(contest: i32) -> String {
    format!("broccoli-director-c{contest}")
}

fn unit_file(service: &str) -> PathBuf {
    Path::new(UNIT_DIR).join(format!("{service}.service"))
}

/// Whether contest `contest`'s relay is installed on this machine.
pub fn relay_installed(contest: i32) -> bool {
    unit_file(&service(contest)).is_file()
}

/// The systemd unit that runs `exe director run` for `contest` against
/// `server`.
pub fn director_unit(exe: &Path, server: &str, contest: i32) -> String {
    format!(
        "[Unit]\n\
         Description=Broccoli director for contest {contest}\n\
         Wants=network-online.target\n\
         After=network-online.target\n\
         \n\
         [Service]\n\
         ExecStart={exe} director run --server {server} --contest {contest} \
         --key-file {key}\n\
         Restart=always\n\
         RestartSec=2\n\
         RestartPreventExitStatus={REFUSED_EXIT}\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        exe = exe.display(),
        key = director_key_file(contest).display(),
    )
}

/// Where contest `contest`'s director runs once installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectorHome {
    /// Inside the contest's relay on this machine, which takes the key
    /// from its file within seconds, with no restart.
    Relay,
    /// As its own service.
    Service,
}

/// Installs contest `contest`'s director with `key`: inside the contest's
/// relay when it is installed on this machine, else as its own service.
pub fn install_director(
    exe: &Path,
    server: &str,
    contest: i32,
    key: &str,
) -> anyhow::Result<DirectorHome> {
    fs::create_dir_all(KEY_DIR)
        .with_context(|| format!("creating {KEY_DIR}; run the install with sudo"))?;
    write_key(&director_key_file(contest), key)?;
    if relay_installed(contest) {
        return Ok(DirectorHome::Relay);
    }
    let name = director_service(contest);
    fs::write(unit_file(&name), director_unit(exe, server, contest))
        .with_context(|| format!("writing {}", unit_file(&name).display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", &name])?;
    // A service already running reads the new key only when it starts.
    systemctl(&["restart", &name])?;
    Ok(DirectorHome::Service)
}

/// Stops contest `contest`'s director's own service, if it has one, and
/// removes it. Its key stays.
fn remove_director_service(contest: i32) -> anyhow::Result<bool> {
    let name = director_service(contest);
    let file = unit_file(&name);
    if !file.is_file() {
        return Ok(false);
    }
    let _ = systemctl(&["disable", "--now", &name]);
    remove(&file)?;
    systemctl(&["daemon-reload"])?;
    Ok(true)
}

/// Stops contest `contest`'s director, wherever it runs, and removes its
/// service and key. A relay running it stops it within seconds and goes on.
pub fn uninstall_director(contest: i32) -> anyhow::Result<()> {
    remove_director_service(contest)?;
    remove(&director_key_file(contest))
}

/// The service of contest `contest`'s CLICS bridge.
pub fn clics_service(contest: i32) -> String {
    format!("broccoli-clics-c{contest}")
}

/// Contest `contest`'s CLICS bridge's broadcast key file.
pub fn clics_key_file(contest: i32) -> PathBuf {
    Path::new(KEY_DIR).join(format!("clics-c{contest}.key"))
}

/// Where contest `contest`'s CLICS bridge keeps its accounts and logs.
pub fn clics_dir(contest: i32) -> PathBuf {
    Path::new(STATE_DIR).join(format!("clics-c{contest}"))
}

/// The systemd unit that runs `exe clics run` for `contest` against
/// `server`, listening on `bind`.
pub fn clics_unit(exe: &Path, server: &str, contest: i32, bind: &str) -> String {
    format!(
        "[Unit]\n\
         Description=Broccoli CLICS bridge for contest {contest}\n\
         Wants=network-online.target\n\
         After=network-online.target\n\
         \n\
         [Service]\n\
         ExecStart={exe} clics run --server {server} --contest {contest} \
         --key-file {key} --dir {dir} --bind {bind}\n\
         Restart=always\n\
         RestartSec=2\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        exe = exe.display(),
        key = clics_key_file(contest).display(),
        dir = clics_dir(contest).display(),
    )
}

/// Installs and starts contest `contest`'s CLICS bridge as a service,
/// reading with `key`.
pub fn install_clics(
    exe: &Path,
    server: &str,
    contest: i32,
    key: &str,
    bind: &str,
) -> anyhow::Result<()> {
    fs::create_dir_all(KEY_DIR)
        .with_context(|| format!("creating {KEY_DIR}; run the install with sudo"))?;
    write_key(&clics_key_file(contest), key)?;
    let unit_file = Path::new(UNIT_DIR).join(format!("{}.service", clics_service(contest)));
    fs::write(&unit_file, clics_unit(exe, server, contest, bind))
        .with_context(|| format!("writing {}", unit_file.display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", &clics_service(contest)])?;
    Ok(())
}

/// Stops contest `contest`'s CLICS bridge and removes its service and key.
/// Its accounts and logs stay in [`clics_dir`], so installing it again
/// keeps the tools' passwords and event tokens.
pub fn uninstall_clics(contest: i32) -> anyhow::Result<()> {
    let name = clics_service(contest);
    // A service already gone is no error: the files go either way.
    let _ = systemctl(&["disable", "--now", &name]);
    for path in [
        Path::new(UNIT_DIR).join(format!("{name}.service")),
        clics_key_file(contest),
    ] {
        remove(&path)?;
    }
    systemctl(&["daemon-reload"])?;
    Ok(())
}

/// The service of contest `contest`'s danmaku agent.
pub fn danmaku_service(contest: i32) -> String {
    format!("broccoli-danmaku-c{contest}")
}

/// Contest `contest`'s danmaku secrets (`danmaku::Secrets`), written by
/// `danmaku init`.
pub fn danmaku_secrets_file(contest: i32) -> PathBuf {
    Path::new(KEY_DIR).join(format!("danmaku-c{contest}.toml"))
}

/// Where contest `contest`'s danmaku agent keeps the session it runs.
pub fn danmaku_dir(contest: i32) -> PathBuf {
    Path::new(STATE_DIR).join(format!("danmaku-c{contest}"))
}

/// The systemd unit that runs `exe danmaku run` for `contest` against
/// `server`.
pub fn danmaku_unit(exe: &Path, server: &str, contest: i32) -> String {
    format!(
        "[Unit]\n\
         Description=Broccoli Bilibili danmaku for contest {contest}\n\
         Wants=network-online.target\n\
         After=network-online.target\n\
         \n\
         [Service]\n\
         ExecStart={exe} danmaku run --server {server} --contest {contest} \
         --secrets {secrets} --dir {dir}\n\
         Restart=always\n\
         RestartSec=5\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        exe = exe.display(),
        secrets = danmaku_secrets_file(contest).display(),
        dir = danmaku_dir(contest).display(),
    )
}

/// Installs and starts contest `contest`'s danmaku agent as a service. Its
/// secrets must be written first (`danmaku init`).
pub fn install_danmaku(exe: &Path, server: &str, contest: i32) -> anyhow::Result<()> {
    let secrets = danmaku_secrets_file(contest);
    if !secrets.is_file() {
        bail!(
            "{} is missing: run `broccoli-feeds danmaku init --contest {contest}` with sudo first",
            secrets.display()
        );
    }
    let unit_file = Path::new(UNIT_DIR).join(format!("{}.service", danmaku_service(contest)));
    fs::write(&unit_file, danmaku_unit(exe, server, contest))
        .with_context(|| format!("writing {}; run the install with sudo", unit_file.display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", &danmaku_service(contest)])?;
    Ok(())
}

/// Stops contest `contest`'s danmaku agent, which ends its Bilibili
/// session, and removes its service and secrets.
pub fn uninstall_danmaku(contest: i32) -> anyhow::Result<()> {
    let name = danmaku_service(contest);
    // A service already gone is no error: the files go either way.
    let _ = systemctl(&["disable", "--now", &name]);
    for path in [
        Path::new(UNIT_DIR).join(format!("{name}.service")),
        danmaku_secrets_file(contest),
    ] {
        remove(&path)?;
    }
    systemctl(&["daemon-reload"])?;
    Ok(())
}

/// Installs and starts contest `contest`'s relay as a service, with `key`,
/// and with `director` the director it runs: a director key already
/// installed here stays when none is given.
pub fn install(
    exe: &Path,
    mediamtx: &Path,
    server: &str,
    contest: i32,
    key: &str,
    director: Option<&str>,
) -> anyhow::Result<()> {
    fs::create_dir_all(KEY_DIR)
        .with_context(|| format!("creating {KEY_DIR}; run the install with sudo"))?;
    write_key(&key_file(contest), key)?;
    if let Some(director) = director {
        write_key(&director_key_file(contest), director)?;
    }
    // The relay runs the director from its key file: a director service of
    // the contest here would post a second list.
    remove_director_service(contest)?;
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

/// Where an installed capture agent's files go, under `root`: `/` on a
/// contestant machine, another directory to stage or test an install, which
/// then starts no service. Uninstalling removes every one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureLayout {
    root: PathBuf,
}

impl CaptureLayout {
    /// The machine's own: under `/`, with the service started.
    pub fn system() -> Self {
        Self::under(Path::new("/"))
    }

    pub fn under(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    /// Whether this is the running system's layout, whose service systemd
    /// starts and stops.
    pub fn is_system(&self) -> bool {
        self.root == Path::new("/")
    }

    pub fn unit_file(&self) -> PathBuf {
        self.root
            .join(UNIT_DIR.trim_start_matches('/'))
            .join(format!("{CAPTURE_SERVICE}.service"))
    }

    /// The machine's enrolment.
    pub fn state_dir(&self) -> PathBuf {
        self.root.join("var/lib/broccoli-capture")
    }

    /// The agent's own copy of this program.
    pub fn lib_dir(&self) -> PathBuf {
        self.root.join("usr/local/lib/broccoli-capture")
    }

    pub fn exe(&self) -> PathBuf {
        self.lib_dir().join("broccoli-feeds")
    }

    /// The agent's own copy of the ffmpeg the server handed out with it.
    pub fn ffmpeg(&self) -> PathBuf {
        self.lib_dir().join("ffmpeg")
    }
}

/// The licence notice and source offer of the static ffmpeg the release
/// serves, written beside every copy the agent installs.
pub const FFMPEG_NOTICE: &str = include_str!("../FFMPEG-NOTICE.txt");

/// The name of [`FFMPEG_NOTICE`] beside the agent's ffmpeg.
pub const FFMPEG_NOTICE_FILE: &str = "FFMPEG-NOTICE.txt";

/// The licence of the ffmpeg the server hands out, the full text of the GNU
/// GPL from its build: it comes beside that ffmpeg and goes beside the
/// agent's copy.
pub const FFMPEG_LICENSE_FILE: &str = "FFMPEG-LICENSE.txt";

/// The systemd unit that runs `exe capture run`, keeping the enrolment in
/// `state`, sending feeds with `ffmpeg`. A machine staff forgot stops for
/// good ([`REFUSED_EXIT`]).
pub fn capture_unit(exe: &Path, state: &Path, ffmpeg: &Path) -> String {
    format!(
        "[Unit]\n\
         Description=Broccoli capture agent: this machine's screen and webcam for the broadcast\n\
         Wants=network-online.target\n\
         After=network-online.target\n\
         \n\
         [Service]\n\
         ExecStart={exe} capture run --dir {state} --ffmpeg {ffmpeg}\n\
         Restart=always\n\
         RestartSec=5\n\
         RestartPreventExitStatus={REFUSED_EXIT}\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        exe = exe.display(),
        state = state.display(),
        ffmpeg = ffmpeg.display(),
    )
}

/// Copies `from` to `to`, beside it first and then renamed over, so a
/// running program's file is never written in place. A file that is
/// already `to` stays.
fn place(from: &Path, to: &Path) -> anyhow::Result<()> {
    if fs::canonicalize(from).ok() == fs::canonicalize(to).ok() {
        return Ok(());
    }
    let dir = to.parent().unwrap_or(Path::new("."));
    let name = to
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let staged = dir.join(format!(".{name}.new"));
    fs::copy(from, &staged)
        .with_context(|| format!("copying {} to {}", from.display(), dir.display()))?;
    fs::rename(&staged, to).with_context(|| format!("installing {}", to.display()))
}

/// Installs the capture agent in `layout`: this program (`exe`) copied to
/// the layout's own place, and its service, started when the layout is the
/// system's. An ffmpeg that came beside `exe`, the one the server hands out
/// with the agent, is copied beside the agent's own copy with its licence,
/// which came beside it, and its notice; the machine's own ffmpeg is used where it is. The machine has
/// enrolled into the layout's state first.
pub fn install_capture(layout: &CaptureLayout, exe: &Path, ffmpeg: &Path) -> anyhow::Result<()> {
    let lib = layout.lib_dir();
    fs::create_dir_all(&lib)
        .with_context(|| format!("creating {}; run the install with sudo", lib.display()))?;
    let own = layout.exe();
    let bundled = ffmpeg.parent().and_then(|dir| fs::canonicalize(dir).ok())
        == exe.parent().and_then(|dir| fs::canonicalize(dir).ok());
    let ffmpeg = if bundled {
        let own_ffmpeg = layout.ffmpeg();
        let license = ffmpeg.with_file_name(FFMPEG_LICENSE_FILE);
        if !license.is_file() {
            bail!(
                "{} came without its licence ({}); run the install command again",
                ffmpeg.display(),
                license.display()
            );
        }
        place(ffmpeg, &own_ffmpeg)?;
        place(&license, &lib.join(FFMPEG_LICENSE_FILE))?;
        let notice = lib.join(FFMPEG_NOTICE_FILE);
        fs::write(&notice, FFMPEG_NOTICE)
            .with_context(|| format!("writing {}", notice.display()))?;
        own_ffmpeg
    } else {
        ffmpeg.to_path_buf()
    };
    place(exe, &own)?;
    let unit_file = layout.unit_file();
    if let Some(dir) = unit_file.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    fs::write(&unit_file, capture_unit(&own, &layout.state_dir(), &ffmpeg))
        .with_context(|| format!("writing {}; run the install with sudo", unit_file.display()))?;
    if layout.is_system() {
        systemctl(&["daemon-reload"])?;
        systemctl(&["enable", "--now", CAPTURE_SERVICE])?;
        // A reinstall enrols again: the running agent restarts on the new one.
        systemctl(&["restart", CAPTURE_SERVICE])?;
    }
    Ok(())
}

/// Removes `path`, a file or a directory, if it is there.
fn remove(path: &Path) -> anyhow::Result<()> {
    let removed = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match removed {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("removing {}", path.display())),
    }
}

/// Stops the capture agent and removes everything its install left: its
/// service, the machine's enrolment and its copy of this program.
pub fn uninstall_capture(layout: &CaptureLayout) -> anyhow::Result<()> {
    if layout.is_system() {
        // A service already gone is no error: the files go either way.
        let _ = systemctl(&["disable", "--now", CAPTURE_SERVICE]);
    }
    for path in [layout.unit_file(), layout.state_dir(), layout.lib_dir()] {
        remove(&path)?;
    }
    if layout.is_system() {
        systemctl(&["daemon-reload"])?;
    }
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
             --director-key-file /etc/broccoli-feeds/director-c7.key \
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
    fn the_director_unit_restarts_the_director_unless_its_key_was_refused() {
        let unit = director_unit(
            Path::new("/opt/broccoli/tools/studio/broccoli-feeds"),
            "http://10.0.0.2:3000",
            7,
        );
        assert!(unit.contains(
            "ExecStart=/opt/broccoli/tools/studio/broccoli-feeds director run \
             --server http://10.0.0.2:3000 --contest 7 \
             --key-file /etc/broccoli-feeds/director-c7.key\n"
        ));
        assert!(unit.contains("Restart=always\n"));
        assert!(unit.contains("RestartPreventExitStatus=4\n"));
        assert_eq!(director_service(7), "broccoli-director-c7");
    }

    #[test]
    fn the_clics_unit_restarts_the_bridge_and_keeps_its_key_in_a_file() {
        let unit = clics_unit(
            Path::new("/opt/broccoli/tools/studio/broccoli-feeds"),
            "http://10.0.0.2:3000",
            7,
            "127.0.0.1:8090",
        );
        assert!(unit.contains(
            "ExecStart=/opt/broccoli/tools/studio/broccoli-feeds clics run \
             --server http://10.0.0.2:3000 --contest 7 \
             --key-file /etc/broccoli-feeds/clics-c7.key \
             --dir /var/lib/broccoli-feeds/clics-c7 --bind 127.0.0.1:8090\n"
        ));
        assert!(unit.contains("Restart=always\n"));
        assert_eq!(clics_service(7), "broccoli-clics-c7");
    }

    #[test]
    fn the_capture_unit_restarts_the_agent_unless_staff_forgot_the_machine() {
        let layout = CaptureLayout::system();
        let unit = capture_unit(
            &layout.exe(),
            &layout.state_dir(),
            Path::new("/usr/bin/ffmpeg"),
        );
        assert!(unit.contains(
            "ExecStart=/usr/local/lib/broccoli-capture/broccoli-feeds capture run \
             --dir /var/lib/broccoli-capture --ffmpeg /usr/bin/ffmpeg\n"
        ));
        assert!(unit.contains("Restart=always\n"));
        assert!(unit.contains("RestartPreventExitStatus=4\n"));
    }

    /// Every file under `dir`.
    fn files(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                found.extend(files(&path));
            } else {
                found.push(path);
            }
        }
        found
    }

    #[test]
    fn uninstalling_the_capture_agent_leaves_nothing_behind() {
        let root =
            std::env::temp_dir().join(format!("broccoli-capture-root-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let layout = CaptureLayout::under(&root);
        assert!(!layout.is_system());
        // The program the install script downloaded, and the enrolment.
        let downloaded = root.join("downloaded-broccoli-feeds");
        fs::write(&downloaded, b"program").unwrap();
        fs::create_dir_all(layout.state_dir()).unwrap();
        fs::write(layout.state_dir().join("enrolment.json"), b"{}").unwrap();

        install_capture(&layout, &downloaded, Path::new("/usr/bin/ffmpeg")).unwrap();
        assert_eq!(fs::read(layout.exe()).unwrap(), b"program");
        let unit = fs::read_to_string(layout.unit_file()).unwrap();
        assert!(unit.contains(&format!("ExecStart={} capture run", layout.exe().display())));
        // Installing again from its own copy keeps it.
        install_capture(&layout, &layout.exe(), Path::new("/usr/bin/ffmpeg")).unwrap();
        assert_eq!(fs::read(layout.exe()).unwrap(), b"program");
        // An ffmpeg handed out with the agent comes along, with its licence
        // and notice, and the service sends feeds with that copy. One that
        // came without its licence is refused.
        let handed_out = root.join("downloaded-ffmpeg");
        fs::write(&handed_out, b"ffmpeg").unwrap();
        let error = install_capture(&layout, &downloaded, &handed_out).unwrap_err();
        assert!(error.to_string().contains("without its licence"), "{error}");
        let license = root.join(FFMPEG_LICENSE_FILE);
        fs::write(&license, b"GNU GENERAL PUBLIC LICENSE").unwrap();
        install_capture(&layout, &downloaded, &handed_out).unwrap();
        assert_eq!(fs::read(layout.ffmpeg()).unwrap(), b"ffmpeg");
        assert_eq!(
            fs::read(layout.lib_dir().join(FFMPEG_LICENSE_FILE)).unwrap(),
            b"GNU GENERAL PUBLIC LICENSE"
        );
        assert_eq!(
            fs::read_to_string(layout.lib_dir().join(FFMPEG_NOTICE_FILE)).unwrap(),
            FFMPEG_NOTICE
        );
        let unit = fs::read_to_string(layout.unit_file()).unwrap();
        assert!(unit.contains(&format!("--ffmpeg {}\n", layout.ffmpeg().display())));
        // Installing again from its own copies keeps them.
        install_capture(&layout, &layout.exe(), &layout.ffmpeg()).unwrap();
        assert_eq!(fs::read(layout.ffmpeg()).unwrap(), b"ffmpeg");
        fs::remove_file(&handed_out).unwrap();
        fs::remove_file(&license).unwrap();

        fs::remove_file(&downloaded).unwrap();
        uninstall_capture(&layout).unwrap();
        assert_eq!(files(&root), Vec::<PathBuf>::new());
        assert!(!layout.lib_dir().exists() && !layout.state_dir().exists());
        // Uninstalling again is no error.
        uninstall_capture(&layout).unwrap();
        fs::remove_dir_all(root).unwrap();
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
