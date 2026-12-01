//! Every transport a node uses carries TLS from its URL alone: Redis at a
//! `rediss://` URL, Postgres at a URL with `sslmode=verify-full` and
//! `sslrootcert`, object storage at an `https://` endpoint. A private CA is
//! trusted the way the platform trusts any CA, through the system store or
//! `SSL_CERT_FILE`; Postgres also reads it from `sslrootcert`. Each server
//! here presents a certificate a CA of the test's own signs, so a connection
//! that skipped verification, or one in clear, fails.
//!
//! One binary of its own, since it sets `SSL_CERT_FILE` for the process.
#![cfg(all(feature = "object-storage", feature = "sea-orm", feature = "test-util"))]

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use testcontainers::core::{ContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{GenericImage, ImageExt};

/// A CA of the test's own and a certificate it signs for `localhost`.
struct Pki {
    dir: tempfile::TempDir,
    ca_pem: String,
    cert_pem: String,
    key_pem: String,
}

impl Pki {
    fn ca_path(&self) -> PathBuf {
        self.dir.path().join("ca.pem")
    }
}

/// The test's PKI, its CA trusted through `SSL_CERT_FILE` for the process.
fn pki() -> &'static Pki {
    static PKI: OnceLock<Pki> = OnceLock::new();
    PKI.get_or_init(|| {
        let ca_key = rcgen::KeyPair::generate().expect("CA key");
        let mut ca = rcgen::CertificateParams::new(Vec::<String>::new()).expect("CA params");
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca.distinguished_name
            .push(rcgen::DnType::CommonName, "broccoli test CA");
        let ca_cert = ca.self_signed(&ca_key).expect("CA cert");
        let issuer = rcgen::Issuer::new(ca, ca_key);
        let key = rcgen::KeyPair::generate().expect("server key");
        let cert = rcgen::CertificateParams::new(vec!["localhost".into()])
            .expect("server params")
            .signed_by(&key, &issuer)
            .expect("server cert");
        let pki = Pki {
            dir: tempfile::tempdir().expect("tempdir"),
            ca_pem: ca_cert.pem(),
            cert_pem: cert.pem(),
            key_pem: key.serialize_pem(),
        };
        std::fs::write(pki.ca_path(), &pki.ca_pem).expect("write CA");
        // SAFETY: set once, before any connection this binary makes reads it.
        unsafe { std::env::set_var("SSL_CERT_FILE", pki.ca_path()) };
        common::tls::install_crypto_provider();
        pki
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn redis_at_a_rediss_url_is_reached_over_tls() {
    let pki = pki();
    let container = GenericImage::new("redis", "7-alpine")
        .with_exposed_port(ContainerPort::Tcp(6380))
        .with_wait_for(WaitFor::message_on_stdout("Ready to accept connections"))
        .with_copy_to("/tls/server.pem", pki.cert_pem.clone().into_bytes())
        .with_copy_to("/tls/server.key", pki.key_pem.clone().into_bytes())
        .with_copy_to("/tls/ca.pem", pki.ca_pem.clone().into_bytes())
        .with_cmd([
            "redis-server",
            "--port",
            "0",
            "--tls-port",
            "6380",
            "--tls-cert-file",
            "/tls/server.pem",
            "--tls-key-file",
            "/tls/server.key",
            "--tls-ca-cert-file",
            "/tls/ca.pem",
            "--tls-auth-clients",
            "no",
        ])
        .start()
        .await
        .expect("start redis with TLS");
    let port = container.get_host_port_ipv4(6380).await.expect("port");

    let conn = common::redis_conn::Conn::new(
        redis::Client::open(format!("rediss://localhost:{port}")).expect("client"),
        common::redis_conn::COMMAND_TIMEOUT,
    );
    let pong: String = conn
        .run(|mut c| async move { redis::cmd("PING").query_async(&mut c).await })
        .await
        .expect("PING over TLS");
    assert_eq!(pong, "PONG");

    let plain = redis::Client::open(format!("redis://localhost:{port}")).expect("client");
    let clear = plain.get_multiplexed_async_connection();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), clear)
            .await
            .map_or(true, |r| r.is_err()),
        "the TLS port refuses a client in clear"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_with_verify_full_is_reached_over_tls() {
    let pki = pki();
    // Postgres reads its key only when the server's own user owns it with no
    // access for others, so the entrypoint installs the copied files so.
    let container = GenericImage::new("postgres", "17-alpine")
        .with_entrypoint("sh")
        .with_exposed_port(ContainerPort::Tcp(5432))
        .with_wait_for(WaitFor::message_on_stderr(
            "database system is ready to accept connections",
        ))
        .with_copy_to("/tls-in/server.pem", pki.cert_pem.clone().into_bytes())
        .with_copy_to("/tls-in/server.key", pki.key_pem.clone().into_bytes())
        .with_env_var("POSTGRES_PASSWORD", "postgres")
        .with_cmd([
            "-c",
            "mkdir -p /tls && cp /tls-in/* /tls/ && chown postgres /tls/* && chmod 600 /tls/server.key \
             && exec docker-entrypoint.sh postgres -c ssl=on \
             -c ssl_cert_file=/tls/server.pem -c ssl_key_file=/tls/server.key",
        ])
        .start()
        .await
        .expect("start postgres with TLS");
    let port = container.get_host_port_ipv4(5432).await.expect("port");
    // The init process restarts the server once; wait for the final one.
    let url = format!(
        "postgres://postgres:postgres@localhost:{port}/postgres?sslmode=verify-full&sslrootcert={}",
        pki.ca_path().display()
    );
    let db = common::boot::wait_for("postgres", &url, || {
        let url = url.clone();
        async move {
            common::db::connect(
                &url,
                &common::db::PgPoolSpec::new(1, 0),
                &common::db::PgSession::new("tls-test", 0, true),
            )
            .await
            .map_err(common::boot::Unreachable::Transient)
        }
    })
    .await
    .expect("connect over TLS");
    use sea_orm::ConnectionTrait;
    let row = db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            "SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()",
        ))
        .await
        .expect("query")
        .expect("row");
    assert!(
        row.try_get::<bool>("", "ssl").expect("ssl"),
        "the session is TLS"
    );
    common::clock::PlatformClock::connect(&url)
        .await
        .expect("the platform clock samples over TLS too");
}

/// An HTTPS endpoint answering every request `200`, for the object-storage
/// client's bucket check.
async fn https_endpoint(pki: &Pki) -> u16 {
    use rustls::pki_types::pem::PemObject;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let certs = vec![
        rustls::pki_types::CertificateDer::from_pem_slice(pki.cert_pem.as_bytes())
            .expect("cert der"),
    ];
    let key =
        rustls::pki_types::PrivateKeyDer::from_pem_slice(pki.key_pem.as_bytes()).expect("key der");
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("protocols")
    .with_no_client_auth()
    .with_single_cert(certs, key)
    .expect("server config");
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(socket).await else {
                    return;
                };
                let mut buf = vec![0u8; 8192];
                let _ = tls.read(&mut buf).await;
                let _ = tls
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
                let _ = tls.shutdown().await;
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn object_storage_at_an_https_endpoint_is_reached_over_tls() {
    let pki = pki();
    let port = https_endpoint(pki).await;
    let store = common::storage::object_storage::ObjectStorageBlobStore::new(
        common::storage::object_storage::ObjectStorageConfig {
            bucket: "broccoli".into(),
            region: "ap-guangzhou".into(),
            endpoint: Some(format!("https://localhost:{port}")),
            access_key: Some("key".into()),
            secret_key: Some("secret".into()),
            path_style: true,
            max_size: 1 << 20,
            temp_dir: None,
        },
        None,
    )
    .expect("client");
    store
        .verify_bucket()
        .await
        .expect("the bucket check succeeds over TLS with the private CA");
}
