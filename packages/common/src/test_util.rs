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
    Postgres::default().with_tag(POSTGRES_TAG)
}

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
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("free port")
        .local_addr()
        .expect("local addr")
        .port();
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
