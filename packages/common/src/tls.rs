//! TLS for every client a node opens: Redis at a `rediss://` URL, Postgres at
//! a URL with `sslmode=verify-full` and `sslrootcert`, object storage at an
//! `https://` endpoint. Redis and object storage trust the public roots and
//! the system's trust store, which honours `SSL_CERT_FILE`, so an operator who
//! runs a private CA installs it there or names its file in that variable.
//! Postgres trusts only the CA file its URL names in `sslrootcert`, which
//! `verify-full` needs. An operator supplies only URLs.
//!
//! A worker in a remote lab reaches these across networks it does not own:
//! [`check_transport`] warns when a URL would carry its traffic in clear to
//! a host outside loopback and private ranges, or names TLS with its
//! certificate checks turned off.

/// Install the process-level rustls crypto provider, once, before any client
/// opens a TLS connection. The build carries more than one provider, so
/// rustls would not pick one itself and a `rediss://` connection would panic.
pub fn install_crypto_provider() {
    // Fails only when a provider is installed already, which is fine.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// What a URL's transport leaves open, when anything does.
#[derive(Debug, PartialEq, Eq)]
pub enum Exposure {
    /// Traffic goes in clear (or may: Postgres's `prefer` falls back to it) to
    /// a host that resolves outside loopback and private ranges.
    Clear { host: String },
    /// TLS without checking the server's certificate (`rediss://...#insecure`,
    /// Postgres `sslmode=require`).
    Unverified { host: String },
}

/// What `url` (a Redis, Postgres or object-storage URL) leaves open.
pub fn exposure(url: &str) -> Option<Exposure> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = split_host_port(host_port);
    let query = rest
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(q));
    let sslmode = query.and_then(|q| q.split('&').find_map(|pair| pair.strip_prefix("sslmode=")));
    let clear = match scheme {
        "redis" | "http" => true,
        "rediss" => {
            if url.ends_with("#insecure") {
                return Some(Exposure::Unverified { host: host.into() });
            }
            false
        }
        "postgres" | "postgresql" => match sslmode {
            Some("verify-full" | "verify-ca") => false,
            Some("require") => return Some(Exposure::Unverified { host: host.into() }),
            _ => true,
        },
        _ => false,
    };
    (clear && !private_host(host, port)).then(|| Exposure::Clear { host: host.into() })
}

/// Log, as an error, what `setting`'s URL leaves open.
pub fn check_transport(setting: &str, url: &str) {
    match exposure(url) {
        Some(Exposure::Clear { host }) => tracing::error!(
            setting,
            %host,
            "{setting} sends its traffic in clear to a host outside loopback and private \
             ranges: use TLS (rediss://, https://, sslmode=verify-full) or a VPN"
        ),
        Some(Exposure::Unverified { host }) => tracing::error!(
            setting,
            %host,
            "{setting} uses TLS without checking the server's certificate: anyone on the path \
             can stand in for {host}"
        ),
        None => {}
    }
}

fn split_host_port(host_port: &str) -> (&str, u16) {
    if let Some(rest) = host_port.strip_prefix('[') {
        let (host, after) = rest.split_once(']').unwrap_or((rest, ""));
        let port = after
            .strip_prefix(':')
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        return (host, port);
    }
    match host_port.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => (host, port.parse().unwrap_or(0)),
        _ => (host_port, 0),
    }
}

/// Whether every address `host` names is loopback or private (RFC 1918,
/// shared address space, link-local, IPv6 unique-local): a network the
/// deployment owns, such as a VPN's. A name that does not resolve counts as
/// not private.
fn private_host(host: &str, port: u16) -> bool {
    use std::net::{IpAddr, ToSocketAddrs};
    let private = |ip: IpAddr| match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    };
    if let Ok(ip) = host.parse::<IpAddr>() {
        return private(ip);
    }
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    match (host, port).to_socket_addrs() {
        Ok(addrs) => {
            let addrs: Vec<_> = addrs.collect();
            !addrs.is_empty() && addrs.iter().all(|a| private(a.ip()))
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traffic_in_clear_beyond_private_networks_is_flagged() {
        let clear = |host: &str| Some(Exposure::Clear { host: host.into() });
        assert_eq!(
            exposure("redis://:pw@203.0.113.7:6379"),
            clear("203.0.113.7")
        );
        assert_eq!(exposure("http://198.51.100.2:8333"), clear("198.51.100.2"));
        assert_eq!(
            exposure("postgres://u:p@203.0.113.7/db?sslmode=prefer"),
            clear("203.0.113.7")
        );
        assert_eq!(
            exposure("postgres://u:p@203.0.113.7/db"),
            clear("203.0.113.7")
        );
        for fine in [
            "redis://127.0.0.1:6379",
            "redis://localhost:6379",
            "redis://10.8.0.1:6379",
            "redis://192.168.1.5:6379",
            "redis://100.64.0.2:6379",
            "redis://[fd00::1]:6379",
            "rediss://203.0.113.7:6380",
            "https://cos.ap-guangzhou.myqcloud.com",
            "postgres://u:p@203.0.113.7/db?sslmode=verify-full&sslrootcert=/ca.pem",
        ] {
            assert_eq!(exposure(fine), None, "{fine}");
        }
        let unverified = |host: &str| Some(Exposure::Unverified { host: host.into() });
        assert_eq!(
            exposure("rediss://10.0.0.1:6380/#insecure"),
            unverified("10.0.0.1")
        );
        assert_eq!(
            exposure("postgres://u:p@10.0.0.1/db?sslmode=require"),
            unverified("10.0.0.1")
        );
    }
}
