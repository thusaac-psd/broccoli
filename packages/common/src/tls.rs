//! TLS for every client a node opens: Redis at a `rediss://` URL, Postgres at
//! a URL with `sslmode=verify-full` and `sslrootcert`, object storage at an
//! `https://` endpoint. Each trusts the public roots and the system's trust
//! store, which honours `SSL_CERT_FILE`, so an operator who runs a private CA
//! installs it there, or names its file in that variable, and supplies only
//! URLs.

/// Install the process-level rustls crypto provider, once, before any client
/// opens a TLS connection. The build carries more than one provider, so
/// rustls would not pick one itself and a `rediss://` connection would panic.
pub fn install_crypto_provider() {
    // Fails only when a provider is installed already, which is fine.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
