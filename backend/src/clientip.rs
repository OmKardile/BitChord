//! Port of main.go's clientIP / forwardedClientIP.
//!
//! The list is append-only as a request passes through proxies, so the *last*
//! entry is the one written by the proxy directly in front of us, and every
//! entry before it was supplied by the client and may be anything at all. The
//! first entry is what an attacker writes to look like somebody else; trusting
//! it made the per-IP limits evadeable by setting a header. The nearest entry
//! has to parse as an address, else the socket address wins.

use std::net::IpAddr;

/// Returns the address our own proxy says the request came from, or "" when
/// the header cannot be trusted.
pub fn forwarded_client_ip(header: &str) -> String {
    let parts: Vec<&str> = header.split(',').collect();
    for i in (0..parts.len()).rev() {
        let mut candidate = parts[i].trim();
        if candidate.is_empty() {
            continue;
        }
        // Strip a port the way Go's SplitHostPort does, when present.
        if let Some(host) = candidate
            .rsplit_once(':')
            .map(|(h, _)| h)
            .filter(|h| h.parse::<IpAddr>().is_ok())
        {
            candidate = host;
        }
        if candidate.parse::<IpAddr>().is_ok() {
            return candidate.to_string();
        }
        return String::new();
    }
    String::new()
}

/// clientIP from a request: trusted X-Forwarded-For first, else the socket address.
pub fn client_ip(headers: &axum::http::HeaderMap, remote_addr: &str, trust_proxy: bool) -> String {
    if trust_proxy {
        let xff = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let forwarded = forwarded_client_ip(xff);
        if !forwarded.is_empty() {
            return forwarded;
        }
    }
    socket_host(remote_addr)
}

/// Go's net.SplitHostPort then host; our remote addrs always carry a port.
pub fn socket_host(remote_addr: &str) -> String {
    if let Some((host, _)) = remote_addr.rsplit_once(':') {
        if host.parse::<IpAddr>().is_ok() {
            return host.to_string();
        }
    }
    remote_addr.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_proxy_appended_hop() {
        let cases = [
            ("single proxy", "203.0.113.7", "203.0.113.7"),
            ("client wrote its own first", "1.2.3.4, 203.0.113.7", "203.0.113.7"),
            ("many forged entries", "9.9.9.9, 8.8.8.8, 203.0.113.7", "203.0.113.7"),
            ("port stripped", "203.0.113.7:51234", "203.0.113.7"),
            ("whitespace tolerated", "  1.2.3.4 ,   203.0.113.7  ", "203.0.113.7"),
            ("trailing comma ignored", "203.0.113.7, ", "203.0.113.7"),
            ("ipv6", "2001:db8::1", "2001:db8::1"),
            ("garbage nearest hop is not trusted", "203.0.113.7, not-an-ip", ""),
            ("empty header", "", ""),
        ];
        for (name, header, want) in cases {
            assert_eq!(forwarded_client_ip(header), want, "case {name}");
        }
    }

    #[test]
    fn ignores_a_forgeable_first_hop() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("x-forwarded-for", "1.2.3.4, 203.0.113.7".parse().unwrap());
        assert_eq!(client_ip(&headers, "10.0.0.1:40000", true), "203.0.113.7");
    }

    #[test]
    fn falls_back_to_the_socket_on_garbage() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("x-forwarded-for", "definitely not an address".parse().unwrap());
        assert_eq!(client_ip(&headers, "10.0.0.1:40000", true), "10.0.0.1");
    }

    #[test]
    fn ignores_the_header_when_no_proxy_is_trusted() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
        assert_eq!(client_ip(&headers, "10.0.0.1:40000", false), "10.0.0.1");
    }
}
