//! Request authorisation: bearer token, or tokenless access protected against
//! DNS rebinding (loopback names, or local names for the public dashboard).

use axum::http::{HeaderMap, StatusCode, header};

use super::Policy;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// Valid bearer token.
    Token,
    /// Valid read-only token, or the public dashboard.
    ReadOnly,
    /// Unauthenticated local request.
    Local,
    Denied(StatusCode, &'static str),
}

fn strip_port(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    match host.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    }
}

pub(crate) fn is_loopback_host(host: &str) -> bool {
    let h = strip_port(host.trim()).to_ascii_lowercase();
    h == "localhost"
        || h.ends_with(".localhost")
        || h == "::1"
        || h.parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// A web page served from this computer: http or https, and the host
/// exactly a loopback name. Other schemes (`tauri://localhost` is any Tauri
/// app's own page) and `*.localhost` names are not.
fn is_loopback_origin(origin: &str) -> bool {
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false;
    };
    let host = strip_port(rest.split('/').next().unwrap_or("")).to_ascii_lowercase();
    matches!(scheme, "http" | "https")
        && (host == "localhost"
            || host == "::1"
            || host
                .parse::<std::net::Ipv4Addr>()
                .is_ok_and(|ip| ip.is_loopback()))
}

/// Sent by another site's page without `Origin` (an image, a `no-cors`
/// fetch). It cannot read the answer, but could hold event streams open. A
/// link followed from there opens a page of its own (`document`) and is fine.
fn is_cross_site(headers: &HeaderMap) -> bool {
    let is = |name: &str, value: &str| headers.get(name).is_some_and(|v| v == value);
    is("sec-fetch-site", "cross-site")
        && !is("sec-fetch-dest", "document")
        && !headers.contains_key(header::ORIGIN)
}

// Never an internet domain, which DNS rebinding needs.
pub fn is_local_name(host: &str) -> bool {
    let h = strip_port(host.trim()).to_ascii_lowercase();
    h.parse::<std::net::IpAddr>().is_ok()
        || h.ends_with(".local")
        || (!h.is_empty() && !h.contains('.'))
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Decide whether a request may proceed. `lan` is true when the server
/// listens on a non-loopback address.
pub(crate) fn check(headers: &HeaderMap, policy: &Policy, lan: bool) -> Access {
    let get = |name| headers.get(name).and_then(|v| v.to_str().ok());
    if let Some(auth) = get(header::AUTHORIZATION) {
        let token = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
            .map(str::trim);
        return match token {
            Some(t)
                if !policy.token.is_empty()
                    && constant_time_eq(t.as_bytes(), policy.token.as_bytes()) =>
            {
                Access::Token
            }
            Some(t)
                if !policy.read_token.is_empty()
                    && constant_time_eq(t.as_bytes(), policy.read_token.as_bytes()) =>
            {
                Access::ReadOnly
            }
            _ => Access::Denied(StatusCode::UNAUTHORIZED, "invalid access token"),
        };
    }
    if lan {
        return if policy.public_dashboard
            && get(header::HOST).is_some_and(is_local_name)
            && !is_cross_site(headers)
        {
            Access::ReadOnly
        } else {
            Access::Denied(StatusCode::UNAUTHORIZED, "access token required")
        };
    }
    if !get(header::HOST).is_some_and(is_loopback_host) {
        return Access::Denied(StatusCode::FORBIDDEN, "requests must address localhost");
    }
    if get(header::ORIGIN).is_some_and(|o| !is_loopback_origin(o)) || is_cross_site(headers) {
        return Access::Denied(
            StatusCode::FORBIDDEN,
            "cross-origin requests are not allowed",
        );
    }
    Access::Local
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn headers(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            if let Ok(v) = HeaderValue::from_str(v) {
                h.insert(k.clone(), v);
            }
        }
        h
    }

    fn policy() -> Policy {
        Policy {
            token: "secret".into(),
            read_token: String::new(),
            allow_control: false,
            mcp: true,
            public_dashboard: false,
        }
    }

    #[test]
    fn host_parsing() {
        assert!(is_loopback_host("localhost:8180"));
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("[::1]:8180"));
        assert!(!is_loopback_host("evil.example:8180"));
        assert!(!is_loopback_host("192.168.1.10:8180"));
        assert!(is_loopback_origin("http://localhost:5173"));
        assert!(is_loopback_origin("https://127.0.0.1"));
        assert!(is_loopback_origin("http://[::1]:8080"));
        assert!(
            !is_loopback_origin("tauri://localhost"),
            "another app's page"
        );
        assert!(!is_loopback_origin("http://evil.localhost"));
        assert!(!is_loopback_origin("null"));
    }

    #[test]
    fn local_access_rules() {
        let p = policy();
        assert_eq!(
            check(&headers(&[(header::HOST, "127.0.0.1:8180")]), &p, false),
            Access::Local
        );
        assert!(matches!(
            check(
                &headers(&[(header::HOST, "attacker.example:8180")]),
                &p,
                false
            ),
            Access::Denied(StatusCode::FORBIDDEN, _)
        ));
        assert!(matches!(
            check(
                &headers(&[
                    (header::HOST, "localhost:8180"),
                    (header::ORIGIN, "https://evil.example")
                ]),
                &p,
                false
            ),
            Access::Denied(StatusCode::FORBIDDEN, _)
        ));
        assert_eq!(
            check(
                &headers(&[
                    (header::HOST, "localhost:8180"),
                    (header::ORIGIN, "http://localhost:3000")
                ]),
                &p,
                false
            ),
            Access::Local
        );
    }

    #[test]
    fn requests_from_another_site_without_an_origin_are_refused() {
        let p = policy();
        let request = |site, dest| {
            headers(&[
                (header::HOST, "localhost:8180"),
                (header::HeaderName::from_static("sec-fetch-site"), site),
                (header::HeaderName::from_static("sec-fetch-dest"), dest),
            ])
        };
        for (site, dest, ok) in [
            ("cross-site", "empty", false),
            ("cross-site", "image", false),
            ("cross-site", "iframe", false),
            ("cross-site", "document", true),
            ("same-origin", "empty", true),
            ("none", "document", true),
        ] {
            let h = request(site, dest);
            assert_eq!(check(&h, &p, false) == Access::Local, ok, "{site} {dest}");
            let public = Policy {
                public_dashboard: true,
                ..policy()
            };
            let read = check(&h, &public, true) == Access::ReadOnly;
            assert_eq!(read, ok, "public dashboard: {site} {dest}");
        }
        let mut with_token = request("cross-site", "empty");
        with_token.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer secret"),
        );
        assert_eq!(check(&with_token, &p, false), Access::Token);
    }

    #[test]
    fn token_rules() {
        let p = policy();
        let ok = headers(&[
            (header::HOST, "10.0.0.5:8180"),
            (header::AUTHORIZATION, "Bearer secret"),
        ]);
        assert_eq!(check(&ok, &p, true), Access::Token);
        let bad = headers(&[
            (header::HOST, "127.0.0.1"),
            (header::AUTHORIZATION, "Bearer nope"),
        ]);
        assert!(matches!(
            check(&bad, &p, false),
            Access::Denied(StatusCode::UNAUTHORIZED, _)
        ));
        let none = headers(&[(header::HOST, "10.0.0.5:8180")]);
        assert!(matches!(
            check(&none, &p, true),
            Access::Denied(StatusCode::UNAUTHORIZED, _)
        ));
        let public = Policy {
            public_dashboard: true,
            ..policy()
        };
        assert_eq!(check(&none, &public, true), Access::ReadOnly);
        assert!(matches!(
            check(&bad, &public, true),
            Access::Denied(StatusCode::UNAUTHORIZED, _)
        ));
        let local = headers(&[(header::HOST, "127.0.0.1:8180")]);
        assert_eq!(check(&local, &public, false), Access::Local);
        for (host, ok) in [
            ("[fe80::1]:8180", true),
            ("bridge.local:8180", true),
            ("bridge", true),
            ("evil.example.com:8180", false),
        ] {
            let h = headers(&[(header::HOST, host)]);
            assert_eq!(check(&h, &public, true) == Access::ReadOnly, ok, "{host}");
        }
        let empty = Policy {
            token: String::new(),
            ..policy()
        };
        assert!(matches!(
            check(
                &headers(&[(header::AUTHORIZATION, "Bearer ")]),
                &empty,
                false
            ),
            Access::Denied(StatusCode::UNAUTHORIZED, _)
        ));
    }
}
