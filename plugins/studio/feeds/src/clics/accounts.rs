//! The two accounts a CLICS tool signs in with, by HTTP Basic: `frozen`,
//! which reads what goes on air, and `full`, which reads every result while
//! a staff member has signed the bridge in. Their passwords are made once,
//! kept in a file only its owner reads, and changed only by `rotate`, so a
//! tool is configured once for the whole contest.

use std::path::Path;

use anyhow::Context;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use rand::RngCore;
use serde::{Deserialize, Serialize};

/// Which view an account reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum View {
    Frozen,
    Full,
}

impl View {
    pub const ALL: [View; 2] = [View::Frozen, View::Full];

    /// The account's username, and the view's directory.
    pub fn name(self) -> &'static str {
        match self {
            Self::Frozen => "frozen",
            Self::Full => "full",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Accounts {
    frozen: String,
    full: String,
}

const FILE: &str = "accounts.json";

fn password() -> String {
    let mut bytes = [0u8; 24];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

impl Accounts {
    fn fresh() -> Self {
        Self {
            frozen: password(),
            full: password(),
        }
    }

    pub fn password(&self, view: View) -> &str {
        match view {
            View::Frozen => &self.frozen,
            View::Full => &self.full,
        }
    }

    /// The accounts kept in `dir`, made there the first time.
    pub fn load_or_make(dir: &Path) -> anyhow::Result<(Self, bool)> {
        let path = dir.join(FILE);
        match std::fs::read(&path) {
            Ok(bytes) => Ok((
                serde_json::from_slice(&bytes)
                    .with_context(|| format!("reading {}", path.display()))?,
                false,
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let accounts = Self::fresh();
                accounts.save(dir)?;
                Ok((accounts, true))
            }
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// New passwords for both accounts, kept in `dir`.
    pub fn rotate(dir: &Path) -> anyhow::Result<Self> {
        let accounts = Self::fresh();
        accounts.save(dir)?;
        Ok(accounts)
    }

    fn save(&self, dir: &Path) -> anyhow::Result<()> {
        private_dir(dir)?;
        let path = dir.join(FILE);
        let staged = dir.join(format!("{FILE}.new"));
        write_private(&staged, &serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&staged, &path).with_context(|| format!("writing {}", path.display()))
    }

    /// The view an `Authorization` header signs in to, if it names an
    /// account with its password.
    pub fn check(&self, header: Option<&str>) -> Option<View> {
        let encoded = header?.strip_prefix("Basic ")?;
        let decoded = String::from_utf8(STANDARD.decode(encoded.trim()).ok()?).ok()?;
        let (user, pass) = decoded.split_once(':')?;
        View::ALL.into_iter().find(|view| {
            view.name() == user && constant_eq(self.password(*view).as_bytes(), pass.as_bytes())
        })
    }
}

/// Equal bytes, compared in a time that tells nothing of where they differ.
fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Makes `dir`, and its parents, and lets only its owner into it, a
/// directory there from before included: the bridge keeps passwords, a
/// staff sign-in and the full view's log, which holds every result the
/// freeze hides.
pub fn private_dir(dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("closing {} to other users", dir.display()))?;
    }
    Ok(())
}

/// Opens `path` with `options`, as a file only its owner may read, one
/// there from before included.
pub fn open_private(
    path: &Path,
    options: &mut std::fs::OpenOptions,
) -> anyhow::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("closing {} to other users", path.display()))?;
    }
    Ok(file)
}

/// Writes `bytes` to a file only its owner may read.
pub fn write_private(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    let mut file = open_private(
        path,
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true),
    )?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basic(user: &str, pass: &str) -> String {
        format!("Basic {}", STANDARD.encode(format!("{user}:{pass}")))
    }

    #[test]
    fn each_account_signs_in_to_its_own_view_only() {
        let accounts = Accounts {
            frozen: "a".repeat(32),
            full: "b".repeat(32),
        };
        let frozen = basic("frozen", &"a".repeat(32));
        assert_eq!(accounts.check(Some(&frozen)), Some(View::Frozen));
        let full = basic("full", &"b".repeat(32));
        assert_eq!(accounts.check(Some(&full)), Some(View::Full));
        assert_eq!(accounts.check(Some(&basic("full", &"a".repeat(32)))), None);
        assert_eq!(accounts.check(Some(&basic("admin", &"b".repeat(32)))), None);
        assert_eq!(accounts.check(Some("Bearer x")), None);
        assert_eq!(accounts.check(None), None);
    }

    #[test]
    fn the_passwords_are_kept_private_and_change_only_on_rotate() {
        let dir =
            std::env::temp_dir().join(format!("broccoli-clics-accounts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (made, new) = Accounts::load_or_make(&dir).unwrap();
        assert!(new);
        assert_ne!(made.frozen, made.full);
        let (again, new) = Accounts::load_or_make(&dir).unwrap();
        assert!(!new);
        assert_eq!(again, made);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
            let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        let rotated = Accounts::rotate(&dir).unwrap();
        assert_ne!(rotated, made);
        assert_eq!(Accounts::load_or_make(&dir).unwrap().0, rotated);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
