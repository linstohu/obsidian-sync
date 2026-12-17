//! Entry guard: decides whether a request may reach the admin plane at all,
//! before any routing. See `docs/05-admin-plane.md` §2.
//!
//! - `private`: the client IP (resolved through `admin.trusted_proxies`) must
//!   lie inside `admin.allowed_cidrs`; otherwise the connection is closed
//!   without a response.
//! - `public`: every request must come from a trusted proxy and carry
//!   `X-Forwarded-Proto: https`; otherwise it is answered with `421`.

use std::{net::IpAddr, sync::Arc};

use axum::http::{HeaderMap, HeaderName};
use ipnet::IpNet;

use crate::{
    config::{AdminAccess, AdminConfig},
    plane::net,
    service::forwarding_check::ForwardingCheck,
};

const X_FORWARDED_PROTO: HeaderName = HeaderName::from_static("x-forwarded-proto");

/// What the guard learned about an admitted request; available to handlers
/// as a request extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Client {
    pub ip: IpAddr,
    /// The browser reached the admin plane over HTTPS (via a trusted proxy).
    pub https: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Admit(Client),
    /// Close the connection without a response.
    Close,
    /// Public mode, but the request did not arrive through a trusted HTTPS
    /// proxy: answer `421`.
    NotHttps,
}

#[derive(Debug, Clone)]
pub struct Guard {
    access: AdminAccess,
    allowed: Vec<IpNet>,
    trusted: Vec<IpNet>,
    forwarding: Option<Arc<ForwardingCheck>>,
}

impl Guard {
    pub fn new(config: &AdminConfig) -> Self {
        Self {
            access: config.access,
            allowed: config.allowed_cidrs.clone(),
            trusted: config.trusted_proxies.clone(),
            forwarding: None,
        }
    }

    /// Warns once when an untrusted proxy forwards requests (docs/08 §3.2).
    #[must_use]
    pub fn with_forwarding_check(mut self, check: Arc<ForwardingCheck>) -> Self {
        self.forwarding = Some(check);
        self
    }

    /// Checked on accept, before any byte is read: in private mode a peer
    /// that is neither allowed nor a trusted proxy is dropped at once.
    pub fn admits_peer(&self, peer: IpAddr) -> bool {
        let peer = peer.to_canonical();
        match self.access {
            AdminAccess::Private => {
                net::is_trusted(peer, &self.allowed) || net::is_trusted(peer, &self.trusted)
            }
            AdminAccess::Public => true,
        }
    }

    /// Checked for every request.
    pub fn admit(&self, peer: IpAddr, headers: &HeaderMap) -> Admission {
        let peer = peer.to_canonical();
        if let Some(check) = &self.forwarding
            && net::untrusted_forwarder(peer, headers, &self.trusted)
        {
            check.untrusted_forwarder(peer);
        }
        let via_trusted_proxy = net::is_trusted(peer, &self.trusted);
        let https = via_trusted_proxy && forwarded_https(headers);
        let ip = net::client_ip(peer, headers, &self.trusted);
        match self.access {
            AdminAccess::Private if net::is_trusted(ip, &self.allowed) => {
                Admission::Admit(Client { ip, https })
            }
            AdminAccess::Private => Admission::Close,
            AdminAccess::Public if https => Admission::Admit(Client { ip, https }),
            AdminAccess::Public => Admission::NotHttps,
        }
    }
}

/// The scheme reported by the nearest proxy: the last `X-Forwarded-Proto`
/// entry.
fn forwarded_https(headers: &HeaderMap) -> bool {
    headers
        .get_all(&X_FORWARDED_PROTO)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .rfind(|entry| !entry.is_empty())
        .is_some_and(|proto| proto.eq_ignore_ascii_case("https"))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn guard(access: AdminAccess, allowed: &[&str], trusted: &[&str]) -> Guard {
        let nets = |list: &[&str]| list.iter().map(|n| n.parse().unwrap()).collect();
        Guard {
            access,
            allowed: nets(allowed),
            trusted: nets(trusted),
            forwarding: None,
        }
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, HeaderValue::from_str(value).unwrap());
        }
        map
    }

    fn ip(value: &str) -> IpAddr {
        value.parse().unwrap()
    }

    #[test]
    fn private_admits_allowed_clients_only() {
        let g = guard(AdminAccess::Private, &["192.168.1.0/24"], &[]);
        assert!(g.admits_peer(ip("192.168.1.7")));
        assert!(g.admits_peer(ip("::ffff:192.168.1.7")));
        assert!(!g.admits_peer(ip("203.0.113.1")));
        assert_eq!(
            g.admit(ip("192.168.1.7"), &HeaderMap::new()),
            Admission::Admit(Client {
                ip: ip("192.168.1.7"),
                https: false
            })
        );
        assert_eq!(
            g.admit(ip("203.0.113.1"), &HeaderMap::new()),
            Admission::Close
        );
    }

    #[test]
    fn private_ignores_forwarded_headers_from_untrusted_peers() {
        let g = guard(AdminAccess::Private, &["192.168.1.0/24"], &[]);
        let spoofed = headers(&[
            ("x-forwarded-for", "192.168.1.7"),
            ("x-forwarded-proto", "https"),
        ]);
        assert_eq!(g.admit(ip("203.0.113.1"), &spoofed), Admission::Close);
        // An allowed direct client does not become "https" by claiming it.
        assert_eq!(
            g.admit(ip("192.168.1.7"), &spoofed),
            Admission::Admit(Client {
                ip: ip("192.168.1.7"),
                https: false
            })
        );
    }

    #[test]
    fn private_resolves_clients_behind_trusted_proxies() {
        let g = guard(AdminAccess::Private, &["192.168.1.0/24"], &["10.0.0.2/32"]);
        // The proxy itself may connect; each request is judged by its client.
        assert!(g.admits_peer(ip("10.0.0.2")));
        let inside = headers(&[
            ("x-forwarded-for", "192.168.1.7"),
            ("x-forwarded-proto", "https"),
        ]);
        assert_eq!(
            g.admit(ip("10.0.0.2"), &inside),
            Admission::Admit(Client {
                ip: ip("192.168.1.7"),
                https: true
            })
        );
        let outside = headers(&[("x-forwarded-for", "203.0.113.1")]);
        assert_eq!(g.admit(ip("10.0.0.2"), &outside), Admission::Close);
        // The proxy's own address is not an allowed client.
        assert_eq!(g.admit(ip("10.0.0.2"), &HeaderMap::new()), Admission::Close);
    }

    #[test]
    fn public_requires_https_through_a_trusted_proxy() {
        let g = guard(AdminAccess::Public, &[], &["10.0.0.2/32"]);
        assert!(g.admits_peer(ip("203.0.113.1")));
        let https = headers(&[
            ("x-forwarded-for", "203.0.113.1"),
            ("x-forwarded-proto", "https"),
        ]);
        assert_eq!(
            g.admit(ip("10.0.0.2"), &https),
            Admission::Admit(Client {
                ip: ip("203.0.113.1"),
                https: true
            })
        );
        // Direct connection, even if it claims https.
        assert_eq!(g.admit(ip("203.0.113.1"), &https), Admission::NotHttps);
        // Through the proxy, but plain http.
        let http = headers(&[("x-forwarded-proto", "http")]);
        assert_eq!(g.admit(ip("10.0.0.2"), &http), Admission::NotHttps);
        assert_eq!(
            g.admit(ip("10.0.0.2"), &HeaderMap::new()),
            Admission::NotHttps
        );
    }

    #[test]
    fn nearest_forwarded_proto_wins() {
        assert!(forwarded_https(&headers(&[(
            "x-forwarded-proto",
            "http, https"
        )])));
        assert!(!forwarded_https(&headers(&[(
            "x-forwarded-proto",
            "https, http"
        )])));
        assert!(forwarded_https(&headers(&[
            ("x-forwarded-proto", "http"),
            ("x-forwarded-proto", "HTTPS"),
        ])));
    }
}
