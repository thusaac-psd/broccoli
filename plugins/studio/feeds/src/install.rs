//! The relay and the capture agent as systemd services: started at boot,
//! restarted when they exit, with their secrets in files only root reads.
//! The setup page prints the one command that installs each.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

use crate::clics::accounts::Accounts;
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

/// One of this program's commands as a systemd service.
struct Unit<'a> {
    description: String,
    exe: &'a Path,
    args: Vec<String>,
    restart_secs: u32,
    /// The exit codes a restart would not change.
    gives_up_on: &'a [u8],
}

impl Unit<'_> {
    /// The unit file. systemd by itself gives up on a service that starts
    /// five times in ten seconds, for good: here only an exit in
    /// `gives_up_on` ends it.
    fn text(&self) -> String {
        let command: Vec<String> = std::iter::once(quoted(&self.exe.to_string_lossy()))
            .chain(self.args.iter().map(|arg| quoted(arg).replace('$', "$$")))
            .collect();
        let gives_up = if self.gives_up_on.is_empty() {
            String::new()
        } else {
            let codes: Vec<String> = self.gives_up_on.iter().map(u8::to_string).collect();
            format!("RestartPreventExitStatus={}\n", codes.join(" "))
        };
        format!(
            "[Unit]\n\
             Description={description}\n\
             Wants=network-online.target\n\
             After=network-online.target\n\
             StartLimitIntervalSec=0\n\
             \n\
             [Service]\n\
             ExecStart={command}\n\
             Restart=always\n\
             RestartSec={secs}\n\
             {gives_up}\
             \n\
             [Install]\n\
             WantedBy=multi-user.target\n",
            description = self.description,
            command = command.join(" "),
            secs = self.restart_secs,
        )
    }
}

/// `word` as one word of a unit's command line, whatever it holds: the
/// program runs from where staff unpacked it, which may be a path with a
/// space.
fn quoted(word: &str) -> String {
    let word = word.replace('%', "%%");
    if !word.is_empty() && !word.contains([' ', '\t', '"', '\'', '\\', ';']) {
        return word;
    }
    format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `command`'s words, then each option with its value.
fn args(command: &[&str], options: &[(&str, String)]) -> Vec<String> {
    command
        .iter()
        .map(|word| (*word).to_string())
        .chain(
            options
                .iter()
                .flat_map(|(name, value)| [(*name).to_string(), value.clone()]),
        )
        .collect()
}

/// The systemd unit that runs `exe relay run` for `contest` against
/// `server`, with MediaMTX at `mediamtx`.
pub fn unit(exe: &Path, mediamtx: &Path, server: &str, contest: i32) -> String {
    Unit {
        description: format!("Broccoli media relay for contest {contest}"),
        exe,
        args: args(
            &["relay", "run"],
            &[
                ("--server", server.to_string()),
                ("--contest", contest.to_string()),
                ("--key-file", key_file(contest).display().to_string()),
                (
                    "--director-key-file",
                    director_key_file(contest).display().to_string(),
                ),
                ("--mediamtx", mediamtx.display().to_string()),
                ("--dir", format!("{STATE_DIR}/c{contest}")),
            ],
        ),
        restart_secs: 2,
        gives_up_on: &[REPLACED_EXIT, REFUSED_EXIT],
    }
    .text()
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

/// The `systemctl` calls that put `service`'s unit file, just written, to
/// work, whether it is new or was running already: a running service reads
/// its keys and its command line only when it starts.
fn start_calls(service: &str) -> [Vec<&str>; 3] {
    [
        vec!["daemon-reload"],
        vec!["enable", service],
        vec!["restart", service],
    ]
}

/// Whether `service` runs now.
fn running(service: &str) -> bool {
    Command::new("systemctl")
        .args(["is-active", "--quiet", service])
        .status()
        .is_ok_and(|status| status.success())
}

/// Starts `service` from its unit file, now and at every boot.
fn start(service: &str) -> anyhow::Result<()> {
    start_calls(service)
        .iter()
        .try_for_each(|call| systemctl(call))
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
    Unit {
        description: format!("Broccoli director for contest {contest}"),
        exe,
        args: args(
            &["director", "run"],
            &[
                ("--server", server.to_string()),
                ("--contest", contest.to_string()),
                (
                    "--key-file",
                    director_key_file(contest).display().to_string(),
                ),
            ],
        ),
        restart_secs: 2,
        gives_up_on: &[REFUSED_EXIT],
    }
    .text()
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
    start(&name)?;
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
    Unit {
        description: format!("Broccoli CLICS bridge for contest {contest}"),
        exe,
        args: args(
            &["clics", "run"],
            &[
                ("--server", server.to_string()),
                ("--contest", contest.to_string()),
                ("--key-file", clics_key_file(contest).display().to_string()),
                ("--dir", clics_dir(contest).display().to_string()),
                ("--bind", bind.to_string()),
            ],
        ),
        restart_secs: 2,
        gives_up_on: &[],
    }
    .text()
}

/// Installs and starts contest `contest`'s CLICS bridge as a service,
/// reading with `key`, and answers the accounts it serves. They are made
/// before it starts: the bridge makes its own where it finds none.
pub fn install_clics(
    exe: &Path,
    server: &str,
    contest: i32,
    key: &str,
    bind: &str,
) -> anyhow::Result<Accounts> {
    fs::create_dir_all(KEY_DIR)
        .with_context(|| format!("creating {KEY_DIR}; run the install with sudo"))?;
    write_key(&clics_key_file(contest), key)?;
    let (accounts, _) = Accounts::load_or_make(&clics_dir(contest))?;
    let unit_file = Path::new(UNIT_DIR).join(format!("{}.service", clics_service(contest)));
    fs::write(&unit_file, clics_unit(exe, server, contest, bind))
        .with_context(|| format!("writing {}", unit_file.display()))?;
    start(&clics_service(contest))?;
    Ok(accounts)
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
    Unit {
        description: format!("Broccoli Bilibili danmaku for contest {contest}"),
        exe,
        args: args(
            &["danmaku", "run"],
            &[
                ("--server", server.to_string()),
                ("--contest", contest.to_string()),
                (
                    "--secrets",
                    danmaku_secrets_file(contest).display().to_string(),
                ),
                ("--dir", danmaku_dir(contest).display().to_string()),
            ],
        ),
        restart_secs: 5,
        gives_up_on: &[],
    }
    .text()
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
    start(&danmaku_service(contest))?;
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

/// The contests other than `contest` whose relay is installed on this
/// machine, by the units in `units`. A relay takes fixed ports, so two on
/// one machine, as a practice contest's left behind, keep each other down.
fn relays_beside(units: &Path, contest: i32) -> Vec<i32> {
    let mut others: Vec<i32> = fs::read_dir(units)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()?
                .strip_prefix("broccoli-feeds-c")?
                .strip_suffix(".service")?
                .parse()
                .ok()
        })
        .filter(|other| *other != contest)
        .collect();
    others.sort_unstable();
    others
}

/// Fails while another contest's relay is installed on this machine, naming
/// the command that removes it.
pub fn check_no_other_relay(exe: &Path, contest: i32) -> anyhow::Result<()> {
    let others = relays_beside(Path::new(UNIT_DIR), contest);
    if others.is_empty() {
        return Ok(());
    }
    let commands: Vec<String> = others
        .iter()
        .map(|other| {
            format!(
                "  sudo {} relay uninstall --contest {other}",
                quoted(&exe.to_string_lossy())
            )
        })
        .collect();
    bail!(
        "another contest's relay is installed on this machine, and two relays cannot share its \
         ports. Remove it first, then run this again:\n{}",
        commands.join("\n")
    )
}

/// Installs and starts contest `contest`'s relay as a service, with `key`,
/// and with `director` the director it runs: a director key already
/// installed here stays when none is given. Answers whether a relay was
/// running, which this restarted.
pub fn install(
    exe: &Path,
    mediamtx: &Path,
    server: &str,
    contest: i32,
    key: &str,
    director: Option<&str>,
) -> anyhow::Result<bool> {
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
    let restarted = running(&service(contest));
    start(&service(contest))?;
    Ok(restarted)
}

/// Where contest `contest`'s installed relay keeps its recordings, and the
/// bytes they take; none when it holds none. An uninstall leaves them.
pub fn recordings_left(contest: i32) -> Option<(PathBuf, u64)> {
    let dir = Path::new(STATE_DIR)
        .join(format!("c{contest}"))
        .join(crate::recording::RECORDINGS);
    let bytes = crate::recording::size_of(&dir);
    (bytes > 0).then_some((dir, bytes))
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
    Unit {
        description: "Broccoli capture agent: this machine's screen and webcam for the broadcast"
            .to_string(),
        exe,
        args: args(
            &["capture", "run"],
            &[
                ("--dir", state.display().to_string()),
                ("--ffmpeg", ffmpeg.display().to_string()),
            ],
        ),
        restart_secs: 5,
        gives_up_on: &[REFUSED_EXIT],
    }
    .text()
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
        start(CAPTURE_SERVICE)?;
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
    fn a_relay_of_another_contest_on_the_machine_is_found() {
        let dir = std::env::temp_dir().join(format!("broccoli-units-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(relays_beside(&dir, 7), Vec::<i32>::new());
        fs::create_dir_all(&dir).unwrap();
        for unit in [
            "broccoli-feeds-c7.service",
            "broccoli-feeds-c12.service",
            "broccoli-feeds-c3.service",
            "broccoli-clics-c9.service",
            "broccoli-feeds-cx.service",
        ] {
            fs::write(dir.join(unit), "").unwrap();
        }
        assert_eq!(relays_beside(&dir, 7), [3, 12]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_service_outlives_any_number_of_exits_and_a_path_with_a_space() {
        let unit = danmaku_unit(
            Path::new("/home/crew/My Downloads/100%/broccoli-feeds"),
            "http://10.0.0.2:3000",
            7,
        );
        // Without it, five quick exits stop the service for good.
        assert!(unit.contains("[Unit]\n") && unit.contains("\nStartLimitIntervalSec=0\n"));
        assert!(unit.contains(
            "ExecStart=\"/home/crew/My Downloads/100%%/broccoli-feeds\" danmaku run --server "
        ));
        assert!(!unit.contains("RestartPreventExitStatus"));
        assert_eq!(quoted(r#"a "b" \c"#), r#""a \"b\" \\c""#);
    }

    #[test]
    fn installing_again_restarts_the_running_service_on_its_new_settings() {
        let calls = start_calls("broccoli-danmaku-c7");
        assert_eq!(calls[0], ["daemon-reload"]);
        assert_eq!(calls[1], ["enable", "broccoli-danmaku-c7"]);
        assert_eq!(calls[2], ["restart", "broccoli-danmaku-c7"]);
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
