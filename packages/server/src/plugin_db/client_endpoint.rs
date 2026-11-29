//! Whether a backend's client is this process: what decides whether closing
//! a plugin connection stops its statement ([`super::CutBy`]). A backend
//! checks its client (`client_connection_check_interval`) by the socket it
//! reads, so closing reaches it only when that socket's other end is this
//! process. Behind anything that forwards the connection (a pooler such as
//! PgBouncer, a proxy) the backend's client is that forwarder, which keeps
//! its side open, so a cut statement is cancelled by pid instead.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use super::CutBy;

/// How a cut statement is stopped, given whether a probe connection's
/// backend checks its client (`checks_client`), the client address its
/// backend reports (`client`, `inet_client_addr()` and
/// `inet_client_port()`; `None` over a Unix socket) and whether an address
/// is one of this process's own TCP endpoints (`ours`). Closing only when
/// the backend checks and its client is this process; cancelling otherwise.
pub(crate) fn decide(
    checks_client: bool,
    client: Option<SocketAddr>,
    ours: impl Fn(SocketAddr) -> bool,
) -> CutBy {
    match client {
        Some(client) if checks_client && ours(normalized(client)) => CutBy::Closing,
        _ => CutBy::Cancelling,
    }
}

/// Whether `addr` is the local end of a TCP socket this process holds: an
/// entry of `/proc/net/tcp` or `tcp6` with that local address whose inode
/// is one of this process's open sockets. False where `/proc` does not say
/// (a platform other than Linux), so the cut falls back to cancelling.
pub(crate) fn is_own_tcp_endpoint(addr: SocketAddr) -> bool {
    let addr = normalized(addr);
    let Ok(fds) = std::fs::read_dir("/proc/self/fd") else {
        return false;
    };
    let inodes: std::collections::HashSet<u64> = fds
        .filter_map(|fd| std::fs::read_link(fd.ok()?.path()).ok())
        .filter_map(|link| {
            link.to_str()?
                .strip_prefix("socket:[")?
                .strip_suffix(']')?
                .parse()
                .ok()
        })
        .collect();
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|table| {
        std::fs::read_to_string(table).is_ok_and(|text| {
            proc_net_entries(&text)
                .into_iter()
                .any(|(local, inode)| local == addr && inodes.contains(&inode))
        })
    })
}

/// The local address and inode of each socket a `/proc/net/tcp` or `tcp6`
/// table lists.
fn proc_net_entries(text: &str) -> Vec<(SocketAddr, u64)> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let local = parse_hex_endpoint(fields.get(1)?)?;
            let inode = fields.get(9)?.parse().ok()?;
            Some((normalized(local), inode))
        })
        .collect()
}

/// `ADDR:PORT` as the kernel prints it: the address in host-order 32-bit
/// words in hex (one for IPv4, four for IPv6), the port in hex.
fn parse_hex_endpoint(text: &str) -> Option<SocketAddr> {
    let (addr, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let words: Vec<u32> = (0..addr.len() / 8)
        .map(|i| u32::from_str_radix(addr.get(i * 8..i * 8 + 8)?, 16).ok())
        .collect::<Option<_>>()?;
    let ip = match words.as_slice() {
        [w] => IpAddr::V4(Ipv4Addr::from(w.to_le_bytes())),
        [a, b, c, d] => {
            let mut bytes = [0u8; 16];
            for (i, w) in [a, b, c, d].iter().enumerate() {
                bytes[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
            }
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

/// `addr` with an IPv4-mapped IPv6 address as the IPv4 one, so a dual-stack
/// socket and the address Postgres reports compare equal.
fn normalized(addr: SocketAddr) -> SocketAddr {
    match addr.ip() {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => SocketAddr::new(IpAddr::V4(v4), addr.port()),
            None => addr,
        },
        IpAddr::V4(_) => addr,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    /// Closing only when the backend checks its client and that client is
    /// this process; a forwarder's address, a Unix socket or a backend that
    /// does not check all fall back to cancelling.
    #[test]
    fn closing_stops_a_statement_only_when_its_backends_client_is_this_process() {
        let ours = |addr: SocketAddr| addr == at("10.0.0.5:41000");
        assert_eq!(
            decide(true, Some(at("10.0.0.5:41000")), ours),
            CutBy::Closing
        );
        assert_eq!(
            decide(true, Some(at("[::ffff:10.0.0.5]:41000")), ours),
            CutBy::Closing,
            "an IPv4-mapped address is the IPv4 one"
        );
        // A pooler that forwards the startup options: the backend checks
        // its client, which is the pooler.
        assert_eq!(
            decide(true, Some(at("10.0.0.9:6432")), ours),
            CutBy::Cancelling
        );
        assert_eq!(
            decide(true, Some(at("10.0.0.5:41001")), ours),
            CutBy::Cancelling
        );
        assert_eq!(decide(true, None, ours), CutBy::Cancelling);
        assert_eq!(
            decide(false, Some(at("10.0.0.5:41000")), ours),
            CutBy::Cancelling
        );
    }

    #[test]
    fn the_kernels_socket_tables_parse() {
        let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:A028 0100007F:1538 01 00000000:00000000 00:00000000 00000000     0        0 4242 1 0000000000000000 20 4 30 10 -1\n";
        assert_eq!(proc_net_entries(tcp), [(at("127.0.0.1:41000"), 4242)]);
        let tcp6 = "  sl  local_address remote_address st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0000000000000000FFFF00000500000A:A028 0000000000000000FFFF00000900000A:1538 01 00000000:00000000 00:00000000 00000000     0        0 77 1 0000000000000000 20 4 30 10 -1\n";
        assert_eq!(
            proc_net_entries(tcp6),
            [(at("10.0.0.5:41000"), 77)],
            "a mapped IPv6 entry is its IPv4 address"
        );
    }

    /// A socket this process opens is found as its own; a port nothing
    /// here holds is not.
    #[test]
    fn this_processs_own_socket_is_found() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stream = std::net::TcpStream::connect(addr).unwrap();
        assert!(is_own_tcp_endpoint(stream.local_addr().unwrap()));
        assert!(is_own_tcp_endpoint(addr), "a listening socket is one too");
        drop((stream, listener));
        assert!(!is_own_tcp_endpoint(at("192.0.2.1:1")));
    }
}
