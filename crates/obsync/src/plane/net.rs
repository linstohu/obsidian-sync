//! Client IP resolution shared by both planes.
//! See `docs/04-sync-plane.md` §2.

use std::net::IpAddr;

use axum::http::{HeaderMap, HeaderName};
use ipnet::IpNet;

const X_FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");

/// Resolves the client IP of a request.
///
/// `X-Forwarded-For` is consulted only when the TCP peer is a trusted proxy.
/// Entries are walked from right to left (nearest hop first), skipping
/// trusted proxies; the first untrusted address is the client. If every
/// entry is trusted, the left-most one is returned. Malformed entries stop
/// the walk and fall back to the peer address.
///
/// IPv4-mapped IPv6 addresses are canonicalised to IPv4 so that CIDR rules
/// written for IPv4 match on dual-stack listeners.
pub fn client_ip(peer: IpAddr, headers: &HeaderMap, trusted_proxies: &[IpNet]) -> IpAddr {
    let peer = peer.to_canonical();
    if !is_trusted(peer, trusted_proxies) {
        return peer;
    }

    let mut entries = Vec::new();
    for value in headers.get_all(&X_FORWARDED_FOR) {
        let Ok(value) = value.to_str() else {
            return peer;
        };
        entries.extend(
            value
                .split(',')
                .map(str::trim)
                .filter(|entry| !entry.is_empty()),
        );
    }

    let mut leftmost = None;
    for entry in entries.iter().rev() {
        let Ok(ip) = entry.parse::<IpAddr>() else {
            return peer;
        };
        let ip = ip.to_canonical();
        if !is_trusted(ip, trusted_proxies) {
            return ip;
        }
        leftmost = Some(ip);
    }
    leftmost.unwrap_or(peer)
}

/// Whether a request looks forwarded by a reverse proxy that is not
/// trusted: it carries `X-Forwarded-For`, comes from a private address and
/// that address is not in `trusted_proxies` (docs/08 §3.2). Public peers are
/// not reported: anyone on the internet can send the header.
pub fn untrusted_forwarder(peer: IpAddr, headers: &HeaderMap, trusted_proxies: &[IpNet]) -> bool {
    let peer = peer.to_canonical();
    headers.contains_key(&X_FORWARDED_FOR) && is_private(peer) && !is_trusted(peer, trusted_proxies)
}

/// Private, shared (CGNAT, used by VPNs), loopback and link-local addresses.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || (a == 100 && (b & 0xc0) == 64)
        }
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// Whether `ip` falls inside any of `nets`.
pub fn is_trusted(ip: IpAddr, nets: &[IpNet]) -> bool {
    nets.iter().any(|net| net.contains(&ip))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn nets(list: &[&str]) -> Vec<IpNet> {
        list.iter().map(|net| net.parse().unwrap()).collect()
    }

    #[test]
    fn untrusted_forwarders_are_private_peers_outside_trusted_proxies() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let forwarded = xff(&["198.51.100.7"]);
        let trusted = nets(&["10.0.0.1/32"]);
        for peer in [
            "10.0.0.5",
            "172.20.0.3",
            "192.168.1.2",
            "127.0.0.1",
            "100.100.1.1",
            "fd00::5",
            "::ffff:10.0.0.5",
        ] {
            assert!(
                untrusted_forwarder(ip(peer), &forwarded, &trusted),
                "{peer}"
            );
        }
        // Trusted, public, or nothing forwarded.
        assert!(!untrusted_forwarder(ip("10.0.0.1"), &forwarded, &trusted));
        assert!(!untrusted_forwarder(
            ip("203.0.113.9"),
            &forwarded,
            &trusted
        ));
        assert!(!untrusted_forwarder(
            ip("100.128.0.1"),
            &forwarded,
            &trusted
        ));
        assert!(!untrusted_forwarder(
            ip("10.0.0.5"),
            &HeaderMap::new(),
            &trusted
        ));
    }

    fn xff(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(X_FORWARDED_FOR, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    fn ip(value: &str) -> IpAddr {
        value.parse().unwrap()
    }

    #[test]
    fn untrusted_peer_ignores_forwarded_for() {
        let resolved = client_ip(
            ip("203.0.113.9"),
            &xff(&["1.2.3.4"]),
            &nets(&["10.0.0.0/8"]),
        );
        assert_eq!(resolved, ip("203.0.113.9"));
    }

    #[test]
    fn trusted_peer_uses_nearest_untrusted_hop() {
        // Client spoofs "6.6.6.6"; the proxy appends the real address.
        let resolved = client_ip(
            ip("10.0.0.2"),
            &xff(&["6.6.6.6, 198.51.100.7"]),
            &nets(&["10.0.0.0/8"]),
        );
        assert_eq!(resolved, ip("198.51.100.7"));
    }

    #[test]
    fn chained_proxies_are_skipped_across_headers() {
        let resolved = client_ip(
            ip("10.0.0.2"),
            &xff(&["198.51.100.7", "10.0.0.3"]),
            &nets(&["10.0.0.0/8"]),
        );
        assert_eq!(resolved, ip("198.51.100.7"));
    }

    #[test]
    fn all_trusted_returns_leftmost() {
        let resolved = client_ip(
            ip("10.0.0.2"),
            &xff(&["10.1.1.1, 10.0.0.3"]),
            &nets(&["10.0.0.0/8"]),
        );
        assert_eq!(resolved, ip("10.1.1.1"));
    }

    #[test]
    fn malformed_entry_falls_back_to_peer() {
        let resolved = client_ip(ip("10.0.0.2"), &xff(&["garbage"]), &nets(&["10.0.0.0/8"]));
        assert_eq!(resolved, ip("10.0.0.2"));
    }

    #[test]
    fn missing_header_returns_peer() {
        let resolved = client_ip(ip("10.0.0.2"), &HeaderMap::new(), &nets(&["10.0.0.0/8"]));
        assert_eq!(resolved, ip("10.0.0.2"));
    }

    #[test]
    fn ipv4_mapped_peer_is_canonicalised() {
        let resolved = client_ip(
            ip("::ffff:10.0.0.2"),
            &xff(&["198.51.100.7"]),
            &nets(&["10.0.0.0/8"]),
        );
        assert_eq!(resolved, ip("198.51.100.7"));
        let untrusted = client_ip(ip("::ffff:203.0.113.9"), &HeaderMap::new(), &[]);
        assert_eq!(untrusted, ip("203.0.113.9"));
    }
}
