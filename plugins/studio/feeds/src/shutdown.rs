//! How a long-running subcommand learns to stop: Ctrl-C at a terminal, or
//! SIGTERM, which systemd sends on `systemctl stop` and at shutdown. Either
//! cancels the token, so the subcommand ends what it holds (a Bilibili
//! session, a relay claim) before it exits.

use tokio_util::sync::CancellationToken;
use tracing::warn;

/// A token cancelled on the first Ctrl-C or SIGTERM. The SIGTERM listener
/// is in place when this returns, so no signal sent after it is missed.
/// Called within a Tokio runtime.
pub fn on_stop() -> CancellationToken {
    let stop = CancellationToken::new();
    let on_signal = stop.clone();
    let mut term = Terminate::listen();
    tokio::spawn(async move {
        let ctrl_c = tokio::select! {
            ctrl_c = tokio::signal::ctrl_c() => ctrl_c,
            () = term.recv() => Ok(()),
        };
        if let Err(e) = ctrl_c {
            warn!("cannot listen for Ctrl-C ({e})");
            term.recv().await;
        }
        on_signal.cancel();
    });
    stop
}

#[cfg(unix)]
struct Terminate(Option<tokio::signal::unix::Signal>);

#[cfg(unix)]
impl Terminate {
    fn listen() -> Self {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(term) => Self(Some(term)),
            Err(e) => {
                warn!("cannot listen for SIGTERM ({e}); only Ctrl-C stops this cleanly");
                Self(None)
            }
        }
    }

    async fn recv(&mut self) {
        match &mut self.0 {
            Some(term) => {
                term.recv().await;
            }
            None => std::future::pending().await,
        }
    }
}

#[cfg(not(unix))]
struct Terminate;

#[cfg(not(unix))]
impl Terminate {
    fn listen() -> Self {
        Self
    }

    async fn recv(&mut self) {
        std::future::pending().await
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sigterm_cancels_the_token() {
        let stop = on_stop();
        // SAFETY: raise sends a signal to this process only; the listener
        // on_stop installed handles it.
        assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
        tokio::time::timeout(std::time::Duration::from_secs(10), stop.cancelled())
            .await
            .expect("SIGTERM cancels the token");
    }
}
