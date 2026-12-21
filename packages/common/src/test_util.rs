//! A real Redis and Postgres for tests, at the versions the platform needs.

pub mod link;

use testcontainers::core::ContainerPort;
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, ContainerRequest, ImageExt};
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::redis::Redis;

/// The Redis image tag every test runs against (the queue needs Redis 7).
pub const REDIS_TAG: &str = "7-alpine";

/// The Redis image, for tests that adjust the container before starting it.
pub fn redis_image() -> ContainerRequest<Redis> {
    Redis::default().with_tag(REDIS_TAG)
}

/// The Postgres image tag every test runs against, the version the
/// platform supports.
pub const POSTGRES_TAG: &str = "17-alpine";

/// The Postgres image, for tests that adjust the container before starting
/// it.
pub fn postgres_image() -> ContainerRequest<Postgres> {
    postgres_image_with(&[])
}

/// [`postgres_image`] with server settings (`name=value`) of the test's own.
/// A command given to the container replaces the image's, so settings go
/// through here to keep [`THROWAWAY`]'s.
pub fn postgres_image_with(settings: &[&str]) -> ContainerRequest<Postgres> {
    let command = THROWAWAY
        .iter()
        .chain(settings)
        .flat_map(|setting| ["-c", setting]);
    Postgres::default()
        .with_tag(POSTGRES_TAG)
        .with_cmd(std::iter::once("postgres").chain(command))
}

/// A test's database never outlives its container, so nothing in it waits
/// for the disk. Only a crash of the machine could lose what these skip; a
/// restarted Postgres keeps every commit.
const THROWAWAY: [&str; 2] = ["fsync=off", "full_page_writes=off"];

/// A started Redis and its URL.
pub async fn redis() -> (ContainerAsync<Redis>, String) {
    let container = redis_image().start().await.expect("start redis");
    let port = container
        .get_host_port_ipv4(6379)
        .await
        .expect("redis port");
    (container, format!("redis://127.0.0.1:{port}"))
}

/// A started Redis on a fixed host port, so that stopping and starting the
/// container keeps its URL, with every write appended and synced so a
/// restart keeps all of it.
pub async fn restartable_redis() -> (ContainerAsync<Redis>, String) {
    let port = fixed_host_port();
    let container = redis_image()
        .with_mapped_port(port, ContainerPort::Tcp(6379))
        .with_cmd([
            "redis-server",
            "--appendonly",
            "yes",
            "--appendfsync",
            "always",
        ])
        .start()
        .await
        .expect("start redis");
    (container, format!("redis://127.0.0.1:{port}"))
}

/// The ports [`fixed_host_port`] hands out: below every operating system's
/// ephemeral range (Linux starts at 32768, macOS and Windows at 49152), where
/// neither the OS nor Docker picks a port for anything that asks for any
/// free one.
const FIXED_PORTS: std::ops::Range<u16> = 20_000..32_000;

/// A host port for a container that is stopped and started again and must
/// keep its port. The port is free while the container is stopped, so one
/// that Docker or the OS could hand to another container or socket, as an
/// ephemeral port, may be taken by the time the container starts again; one
/// from [`FIXED_PORTS`] is never handed out that way. Each call in a process
/// takes the next port, and processes start at different ones, so two
/// tests never pick the same port.
fn fixed_host_port() -> u16 {
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);
    let span = u32::from(FIXED_PORTS.end - FIXED_PORTS.start);
    let first = std::process::id().wrapping_mul(97) % span;
    for _ in 0..span {
        let offset = (first + NEXT.fetch_add(1, Ordering::Relaxed)) % span;
        let port = FIXED_PORTS.start + offset as u16;
        // Docker publishes on every address, so the port must be free on
        // all of them.
        if std::net::TcpListener::bind(("0.0.0.0", port)).is_ok() {
            return port;
        }
    }
    panic!("no free port in {FIXED_PORTS:?}");
}

/// Start a stopped [`restartable_redis`] again and wait until it accepts
/// connections (with its data loaded), as it reports in its log.
pub async fn start_again(container: &ContainerAsync<Redis>) {
    let ready = || async {
        let log = container.stdout_to_vec().await.unwrap_or_default();
        String::from_utf8_lossy(&log)
            .matches("Ready to accept connections")
            .count()
    };
    let before = ready().await;
    container.start().await.expect("restart redis");
    while ready().await <= before {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Make a pending stream entry look idle for `idle` without waiting, keeping
/// its owner: `XCLAIM ... IDLE` sets the idle time a consumer group reports.
pub async fn age_entry(
    conn: &mut redis::aio::MultiplexedConnection,
    stream: &str,
    group: &str,
    owner: &str,
    id: &str,
    idle: std::time::Duration,
) {
    let _: Vec<String> = redis::cmd("XCLAIM")
        .arg(stream)
        .arg(group)
        .arg(owner)
        .arg(0)
        .arg(id)
        .arg("IDLE")
        .arg(idle.as_millis() as u64)
        .arg("JUSTID")
        .query_async(conn)
        .await
        .expect("age the entry");
}

/// The cargo profile directory that holds the worker's platform tools
/// (`broccoli-compare`, `broccoli-source-guard`), built once per test process. A test that runs an
/// operation through a real sandbox needs them, so it builds them itself
/// rather than relying on an earlier `cargo build`. They build into
/// `target/test-tools`, a target directory of their own, so the build does not
/// wait on the `cargo test` running it.
pub fn platform_tools_build_dir() -> std::path::PathBuf {
    static DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = root.join("target/test-tools");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| env!("CARGO").to_string());
        let status = std::process::Command::new(cargo)
            .current_dir(&root)
            .args(["build", "--offline", "--locked"])
            .args(["-p", "broccoli-compare", "-p", "broccoli-source-guard"])
            .arg("--target-dir")
            .arg(&target)
            .status()
            .expect("run cargo to build the platform tools");
        assert!(
            status.success(),
            "building the platform tools failed: {status}"
        );
        target.join("debug")
    })
    .clone()
}
