//! A network link between a node and a service it reaches, as a TCP proxy a
//! test steers: a one-way delay on every byte (a round trip costs twice it),
//! head-of-line stalls where a lost segment waits out its retransmission,
//! connection resets, and partitions.
//!
//! A partition delivers nothing either way while it lasts, and every
//! connection open when it began is closed once it heals, the way a NAT
//! between a lab and the cloud forgets its flows during a long outage. A
//! connection made during the partition waits, then works once it heals.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Phase {
    partitioned: bool,
    /// Moves at every partition and every reset: a connection made in an
    /// earlier epoch is closed before it delivers again.
    epoch: u64,
}

struct State {
    one_way_us: AtomicU64,
    /// Every this many chunks (0: never) waits `stall_us` more.
    stall_every: AtomicU64,
    stall_us: AtomicU64,
    chunks: AtomicU64,
    /// Requests that followed an answer, or opened a connection: round trips.
    turns: AtomicU64,
    phase: watch::Sender<Phase>,
}

impl State {
    /// When a chunk read now is due at the far end.
    fn due(&self) -> Instant {
        let mut delay = self.one_way_us.load(Ordering::Relaxed);
        let every = self.stall_every.load(Ordering::Relaxed);
        if every > 0 && (self.chunks.fetch_add(1, Ordering::Relaxed) + 1).is_multiple_of(every) {
            delay += self.stall_us.load(Ordering::Relaxed);
        }
        Instant::now() + Duration::from_micros(delay)
    }
}

/// A proxy to one upstream. Dropping it stops accepting; open connections
/// end with their peers.
pub struct Link {
    addr: SocketAddr,
    state: Arc<State>,
    accept: tokio::task::JoinHandle<()>,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.accept.abort();
    }
}

impl Link {
    /// A link to `upstream` with no delay, listening on a port of its own.
    pub async fn start(upstream: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind link");
        let addr = listener.local_addr().expect("link addr");
        let state = Arc::new(State {
            one_way_us: AtomicU64::new(0),
            stall_every: AtomicU64::new(0),
            stall_us: AtomicU64::new(0),
            chunks: AtomicU64::new(0),
            turns: AtomicU64::new(0),
            phase: watch::channel(Phase {
                partitioned: false,
                epoch: 0,
            })
            .0,
        });
        let accept = tokio::spawn({
            let state = state.clone();
            async move {
                while let Ok((client, _)) = listener.accept().await {
                    let _ = client.set_nodelay(true);
                    tokio::spawn(carry(client, upstream, state.clone()));
                }
            }
        });
        Self {
            addr,
            state,
            accept,
        }
    }

    /// The port a client connects to instead of the upstream's.
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// `url` with its `host:port` replaced by this link's.
    pub fn url_for(&self, url: &str, upstream_port: u16) -> String {
        let at = format!(":{upstream_port}");
        assert!(url.contains(&at), "{url} names port {upstream_port}");
        url.replacen(&at, &format!(":{}", self.port()), 1)
    }

    /// Every byte arrives `one_way` after it was sent.
    pub fn set_one_way_delay(&self, one_way: Duration) {
        self.state
            .one_way_us
            .store(one_way.as_micros() as u64, Ordering::Relaxed);
    }

    /// Every `every`-th chunk, either way, waits `extra` more, and the bytes
    /// behind it with it: a lost segment's retransmission. `every = 0` stops.
    pub fn set_stalls(&self, every: u64, extra: Duration) {
        self.state
            .stall_us
            .store(extra.as_micros() as u64, Ordering::Relaxed);
        self.state.stall_every.store(every, Ordering::Relaxed);
    }

    /// Round trips clients have made across this link: each run of bytes to
    /// the upstream after an answer (or first on its connection) is one.
    pub fn round_trips(&self) -> u64 {
        self.state.turns.load(Ordering::SeqCst)
    }

    /// Close every open connection, as a reset does; new ones work.
    pub fn reset(&self) {
        self.state.phase.send_modify(|p| p.epoch += 1);
    }

    /// Deliver nothing until [`heal`](Self::heal).
    pub fn partition(&self) {
        self.state.phase.send_modify(|p| {
            p.partitioned = true;
            p.epoch += 1;
        });
    }

    /// End a partition: what waited is delivered on connections made during
    /// it; those made before it are closed.
    pub fn heal(&self) {
        self.state.phase.send_modify(|p| p.partitioned = false);
    }
}

/// Carry one connection both ways until either side ends or its epoch
/// passes.
async fn carry(client: TcpStream, upstream: SocketAddr, state: Arc<State>) {
    let mut phase = state.phase.subscribe();
    let born = phase.borrow().epoch;
    // A connection made during a partition reaches its upstream only once
    // the partition heals.
    if phase.wait_for(|p| !p.partitioned).await.is_err() {
        return;
    }
    let Ok(server) = TcpStream::connect(upstream).await else {
        return;
    };
    let _ = server.set_nodelay(true);
    let (client_read, client_write) = client.into_split();
    let (server_read, server_write) = server.into_split();
    // Whether the last bytes read went to the upstream: a request.
    let asking = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let up = pump(
        client_read,
        server_write,
        state.clone(),
        born,
        Turn::Ask(asking.clone()),
    );
    let down = pump(server_read, client_write, state, born, Turn::Answer(asking));
    // Either direction ending ends both, dropping every half.
    tokio::select! {
        _ = up => {}
        _ = down => {}
    }
}

/// Which way a pump carries, for counting round trips.
enum Turn {
    Ask(Arc<std::sync::atomic::AtomicBool>),
    Answer(Arc<std::sync::atomic::AtomicBool>),
}

impl Turn {
    fn read(&self, state: &State) {
        match self {
            Self::Ask(asking) => {
                if !asking.swap(true, Ordering::SeqCst) {
                    state.turns.fetch_add(1, Ordering::SeqCst);
                }
            }
            Self::Answer(asking) => asking.store(false, Ordering::SeqCst),
        }
    }
}

/// Carry one direction: each chunk read is due its delay after the read and
/// never before the chunk ahead of it, delivered only outside a partition
/// and only while the connection's epoch is current.
async fn pump(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    state: Arc<State>,
    born: u64,
    turn: Turn,
) {
    let (tx, mut rx) = mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
    let read = {
        let state = state.clone();
        async move {
            let mut last = Instant::now();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match from.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => {
                        turn.read(&state);
                        last = state.due().max(last);
                        if tx.send((last, buf[..n].to_vec())).is_err() {
                            return;
                        }
                    }
                }
            }
        }
    };
    let write = async move {
        let mut phase = state.phase.subscribe();
        while let Some((due, bytes)) = rx.recv().await {
            tokio::time::sleep_until(due).await;
            let Ok(now) = phase.wait_for(|p| !p.partitioned).await.map(|p| *p) else {
                return;
            };
            if now.epoch != born || to.write_all(&bytes).await.is_err() {
                return;
            }
        }
    };
    // The read side ending (EOF) still delivers what it read.
    let (_, ()) = tokio::join!(read, write);
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn echo() -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let (mut r, mut w) = s.split();
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
            }
        });
        addr
    }

    async fn round_trip(s: &mut TcpStream, byte: u8) -> std::io::Result<u8> {
        s.write_all(&[byte]).await?;
        let mut b = [0u8; 1];
        if s.read(&mut b).await? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        Ok(b[0])
    }

    /// Time is paused: the delay is what the clock advanced by, not what a
    /// loaded machine happened to take.
    #[tokio::test(start_paused = true)]
    async fn a_round_trip_costs_twice_the_one_way_delay() {
        let link = Link::start(echo().await).await;
        link.set_one_way_delay(Duration::from_millis(40));
        let mut s = TcpStream::connect(("127.0.0.1", link.port()))
            .await
            .unwrap();
        let start = Instant::now();
        assert_eq!(round_trip(&mut s, 7).await.unwrap(), 7);
        assert_eq!(start.elapsed(), Duration::from_millis(80));
        assert_eq!(round_trip(&mut s, 8).await.unwrap(), 8);
        assert_eq!(link.round_trips(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_partition_closes_the_connections_it_cut_and_lets_new_ones_through() {
        let link = Link::start(echo().await).await;
        let mut before = TcpStream::connect(("127.0.0.1", link.port()))
            .await
            .unwrap();
        assert_eq!(round_trip(&mut before, 1).await.unwrap(), 1);

        link.partition();
        let mut during = TcpStream::connect(("127.0.0.1", link.port()))
            .await
            .unwrap();
        let waiting = tokio::spawn(async move { round_trip(&mut during, 2).await });
        tokio::time::sleep(Duration::from_secs(180)).await;
        assert!(
            !waiting.is_finished(),
            "nothing is delivered in a partition"
        );

        link.heal();
        assert_eq!(waiting.await.unwrap().unwrap(), 2);
        assert!(
            round_trip(&mut before, 3).await.is_err(),
            "a connection the partition cut is closed"
        );
    }
}
