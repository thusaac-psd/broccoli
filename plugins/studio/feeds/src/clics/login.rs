//! Signing a staff member in to the bridge, for the full view: the device
//! sign-in the CLIs use (a code entered in the browser), with the session
//! kept in the bridge's own file ([`super::run::STAFF_FILE`], mode 0600)
//! rather than the person's. The bridge refreshes it as it reads, for as
//! long as its refresh token lasts.

use std::path::Path;
use std::time::Instant;

use anyhow::{Context, bail};
use broccoli_cli_core::api::auth::DeviceCodeResponse;
use broccoli_cli_core::client::{Client, persist_session_in};
use broccoli_cli_core::credentials::{CredentialsFile, StoredTokens};
use broccoli_cli_core::device::{DevicePoll, Step};
use broccoli_cli_core::server::ServerUrl;
use broccoli_cli_core::session::Session;

/// The server at `server` and the bridge's staff session file in `dir`.
fn place(server: &str, dir: &Path) -> anyhow::Result<(ServerUrl, CredentialsFile)> {
    let server = server
        .parse()
        .with_context(|| format!("the server address {server}"))?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok((
        server,
        CredentialsFile::at(dir.join(super::run::STAFF_FILE)),
    ))
}

/// Signs a staff member in to `server` for the bridge whose state is in
/// `dir`, telling the person the code to enter (`on_code`). Blocks until
/// they do, or the code expires. Returns who signed in.
pub fn login(
    server: &str,
    dir: &Path,
    on_code: impl FnOnce(&DeviceCodeResponse),
) -> anyhow::Result<String> {
    let (server, store) = place(server, dir)?;
    let server = &server;
    let store = &store;
    let client = Client::anonymous(server);
    let code = client
        .request_device_code()
        .with_context(|| format!("asking {server} for a sign-in code"))?;
    on_code(&code);
    let mut poll = DevicePoll::new(&code, Instant::now());
    while let Some(wait) = poll.next_wait(Instant::now()) {
        std::thread::sleep(wait);
        let answer = match client.poll_device_token(&code.device_code) {
            Ok(answer) => answer,
            Err(e) => {
                tracing::warn!("waiting for the sign-in: {e}");
                poll.on_network_error();
                continue;
            }
        };
        match poll.on_response(answer) {
            Step::Continue => {}
            Step::Authorized(token) => {
                persist_session_in(store, server, &token)?;
                return signed_in_as(server, store);
            }
            Step::Expired => bail!("the code expired before it was entered; sign in again"),
            Step::Denied => bail!("the sign-in was refused"),
            Step::Unexpected(error) => bail!("the server answered the sign-in with {error}"),
        }
    }
    bail!("the code expired before it was entered; sign in again")
}

/// Keeps `access_token` (a staff member's, such as one copied from the web
/// UI) as the bridge's staff session, as [`login`] does once the code is
/// entered. Returns who it signs in as.
pub fn login_with_token(server: &str, dir: &Path, access_token: &str) -> anyhow::Result<String> {
    let (server, store) = place(server, dir)?;
    persist_session_in(&store, &server, access_token)?;
    signed_in_as(&server, &store)
}

/// Who the session kept in `store` for `server` signs in as.
fn signed_in_as(server: &ServerUrl, store: &CredentialsFile) -> anyhow::Result<String> {
    let tokens: StoredTokens = store
        .read(server)
        .context("no staff member is signed in to the bridge")?;
    let client = Client::new(Session::stored(server.clone(), tokens, store.clone()));
    Ok(client.me().context("asking who is signed in")?.username)
}

/// Signs the bridge's staff member out: the full view stops at its next
/// read. True when one was signed in.
pub fn logout(server: &str, dir: &Path) -> anyhow::Result<bool> {
    let (server, store) = place(server, dir)?;
    let server = &server;
    let tokens = store.read(server);
    if let Some(tokens) = &tokens {
        // The server forgets the session too; a server that cannot be
        // reached still loses it here.
        if let Err(e) = Client::anonymous(server).logout(&tokens.refresh_token) {
            tracing::warn!("telling the server of the sign-out: {e}");
        }
    }
    store.lock()?.remove(server)
}
