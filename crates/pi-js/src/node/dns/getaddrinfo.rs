//! `dns.lookup` and `dns.lookupService` as Node runs them: Node's IDNA mapping, then the
//! system `getaddrinfo` (`GetAddrInfoW` on Windows) with Node's family and flags, and libuv's
//! error translation. Both block, so callers run them on a worker thread.

#![allow(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// How a lookup failed: a libuv error name (`EAI_NONAME`, `EINVAL`, ...) or, for `EAI_SYSTEM`,
/// the system errno.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Uv(&'static str),
    // Only Unix C libraries report EAI_SYSTEM.
    #[cfg(unix)]
    Errno(i32),
}

/// `ada::idna::to_ascii` as Node calls it on names for getaddrinfo and DNS queries: UTS #46
/// ToASCII without the forbidden-character check, and an empty name when it fails.
pub(crate) fn node_to_ascii(name: &str) -> String {
    idna::domain_to_ascii_cow(name.as_bytes(), idna::AsciiDenyList::EMPTY).map(String::from).unwrap_or_default()
}

/// The name Node hands to `uv_getaddrinfo`: ada's UTS #46 ToASCII, which yields an empty name
/// when it fails, read as a C string, so it ends at the first NUL. ada's output is ASCII, so
/// libuv's own IDNA step leaves it as is and only rejects an empty name or one that does not fit
/// its 256-byte buffer with the terminating NUL.
pub(crate) fn ascii_host(host: &str) -> Result<String, Failure> {
    let mapped = node_to_ascii(host);
    let name = mapped.split('\0').next().unwrap_or_default();
    if name.is_empty() || name.len() >= 256 {
        return Err(Failure::Uv("EINVAL"));
    }
    Ok(name.to_owned())
}

/// `uv_inet_ntop`: as std's formatting, but an IPv4-compatible address (`::a.b.c.d`) keeps its
/// dotted tail as libuv prints it.
pub(crate) fn format_ip(ip: IpAddr) -> String {
    match ip {
        IpAddr::V6(v6) => {
            let words = v6.segments();
            let compatible = words[..6].iter().all(|&word| word == 0) && words[6] != 0;
            if compatible {
                let [.., a, b, c, d] = v6.octets();
                return format!("::{}", Ipv4Addr::new(a, b, c, d));
            }
            v6.to_string()
        }
        IpAddr::V4(v4) => v4.to_string(),
    }
}

/// `uv_inet_pton` followed by `uv_inet_ntop`, as `canonicalizeIP` does: IPv6 loses its scope.
pub(crate) fn canonical_ip(text: &str) -> Option<String> {
    if let Ok(v4) = text.parse::<Ipv4Addr>() {
        return Some(v4.to_string());
    }
    let address = text.split_once('%').map_or(text, |(address, _)| address);
    address.parse::<Ipv6Addr>().ok().map(|v6| format_ip(IpAddr::V6(v6)))
}

pub(crate) fn ipv6_bytes(text: &str) -> Option<Vec<u8>> {
    let address = text.split_once('%').map_or(text, |(address, _)| address);
    address.parse::<Ipv6Addr>().ok().map(|v6| v6.octets().to_vec())
}

/// Addresses in the order the system returned them, for a name from `ascii_host` and Node's
/// family (0, 4, or 6) and flags.
pub(crate) fn lookup(host: &str, family: u8, flags: i32) -> Result<Vec<IpAddr>, Failure> {
    platform::getaddrinfo(host, family, flags)
}

pub(crate) fn name_info(address: SocketAddr) -> Result<(String, String), Failure> {
    platform::getnameinfo(address)
}

#[cfg(unix)]
#[path = "getaddrinfo_unix.rs"]
mod platform;

#[cfg(windows)]
#[path = "getaddrinfo_windows.rs"]
mod platform;

#[cfg(test)]
mod tests {
    use super::*;

    // Accepted names are those Node 22 passed on to getaddrinfo (ENOTFOUND or an answer);
    // rejected ones failed with EINVAL.
    #[test]
    fn ascii_host_matches_node() {
        let ok = |name: &str| ascii_host(name).ok();
        assert_eq!(ok("LOCALHOST").as_deref(), Some("localhost"));
        assert_eq!(ok("localhost\u{3002}").as_deref(), Some("localhost."));
        assert_eq!(ok("\u{2603}.invalid").as_deref(), Some("xn--n3h.invalid"));
        assert_eq!(ok("fa\u{df}.invalid").as_deref(), Some("xn--fa-hia.invalid"));
        assert_eq!(ok("localhost\0garbage").as_deref(), Some("localhost"));
        for name in ["a b.invalid", "A_B%.invalid", "xn--55qx5d.invalid", "..", "."] {
            assert!(ascii_host(name).is_ok(), "{name}");
        }
        let long = format!("{}\u{e9}", "a".repeat(250));
        for name in ["xn--a.invalid", "a\u{200d}b.invalid", "localhost\0\u{200d}", "\0x", long.as_str()] {
            assert_eq!(ascii_host(name), Err(Failure::Uv("EINVAL")), "{name}");
        }
        assert_eq!(ascii_host(&"a".repeat(255)), Ok("a".repeat(255)));
        assert_eq!(ascii_host(&"a".repeat(256)), Err(Failure::Uv("EINVAL")));
    }

    #[test]
    fn formats_addresses_like_libuv() {
        assert_eq!(canonical_ip("::ffff:1.2.3.4").as_deref(), Some("::ffff:1.2.3.4"));
        assert_eq!(canonical_ip("::1.2.3.4").as_deref(), Some("::1.2.3.4"));
        assert_eq!(canonical_ip("0:0::1").as_deref(), Some("::1"));
        assert_eq!(canonical_ip("::2").as_deref(), Some("::2"));
        assert_eq!(canonical_ip("fe80::1%eth0").as_deref(), Some("fe80::1"));
        assert_eq!(canonical_ip("1.2.3"), None);
        assert_eq!(canonical_ip("01.2.3.4"), None);
    }
}
