//! `getaddrinfo` and `getnameinfo` through libc, with libuv's `uv__getaddrinfo_translate_error`.

use std::ffi::{CString, c_int};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use super::Failure;

// EAI_* codes the libc crate leaves out for a target; libuv maps them when the C library has them.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const ADDRFAMILY: Option<c_int> = Some(-9);
#[cfg(any(target_vendor = "apple", target_os = "android", target_os = "freebsd"))]
const ADDRFAMILY: Option<c_int> = Some(1);
#[cfg(not(any(
    all(target_os = "linux", target_env = "gnu"),
    target_vendor = "apple",
    target_os = "android",
    target_os = "freebsd"
)))]
const ADDRFAMILY: Option<c_int> = None;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const CANCELED: Option<c_int> = Some(-101);
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
const CANCELED: Option<c_int> = None;
#[cfg(any(target_vendor = "apple", target_os = "android", target_os = "freebsd"))]
const BADHINTS_PROTOCOL: Option<(c_int, c_int)> = Some((12, 13));
#[cfg(not(any(target_vendor = "apple", target_os = "android", target_os = "freebsd")))]
const BADHINTS_PROTOCOL: Option<(c_int, c_int)> = None;
#[cfg(any(target_os = "linux", target_vendor = "apple", target_os = "android"))]
const NODATA: Option<c_int> = Some(libc::EAI_NODATA);
#[cfg(not(any(target_os = "linux", target_vendor = "apple", target_os = "android")))]
const NODATA: Option<c_int> = None;

fn translate(code: c_int) -> Failure {
    let name = match code {
        libc::EAI_AGAIN => "EAI_AGAIN",
        libc::EAI_BADFLAGS => "EAI_BADFLAGS",
        libc::EAI_FAIL => "EAI_FAIL",
        libc::EAI_FAMILY => "EAI_FAMILY",
        libc::EAI_MEMORY => "EAI_MEMORY",
        libc::EAI_NONAME => "EAI_NONAME",
        libc::EAI_OVERFLOW => "EAI_OVERFLOW",
        libc::EAI_SERVICE => "EAI_SERVICE",
        libc::EAI_SOCKTYPE => "EAI_SOCKTYPE",
        libc::EAI_SYSTEM => {
            let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            return Failure::Errno(errno);
        }
        code if Some(code) == NODATA => "EAI_NODATA",
        code if Some(code) == ADDRFAMILY => "EAI_ADDRFAMILY",
        code if Some(code) == CANCELED => "EAI_CANCELED",
        code if BADHINTS_PROTOCOL.is_some_and(|(badhints, _)| code == badhints) => "EAI_BADHINTS",
        code if BADHINTS_PROTOCOL.is_some_and(|(_, protocol)| code == protocol) => "EAI_PROTOCOL",
        // libuv asserts on a code it does not know.
        _ => "UNKNOWN",
    };
    Failure::Uv(name)
}

pub(super) fn getaddrinfo(host: &str, family: u8, flags: i32) -> Result<Vec<IpAddr>, Failure> {
    let host = CString::new(host).map_err(|_| Failure::Uv("EINVAL"))?;
    // SAFETY: an all-zero `addrinfo` is the documented empty hints value.
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_family = match family {
        4 => libc::AF_INET,
        6 => libc::AF_INET6,
        _ => libc::AF_UNSPEC,
    };
    hints.ai_socktype = libc::SOCK_STREAM;
    hints.ai_flags = flags;
    let mut list: *mut libc::addrinfo = std::ptr::null_mut();
    // SAFETY: `host` is NUL-terminated, the service may be null, and `list` receives a list that
    // is freed below with `freeaddrinfo`.
    let code = unsafe { libc::getaddrinfo(host.as_ptr(), std::ptr::null(), &hints, &mut list) };
    if code != 0 {
        return Err(translate(code));
    }
    let mut found = Vec::new();
    let Some(list) = std::ptr::NonNull::new(list) else {
        return Ok(Vec::new());
    };
    // SAFETY: The resolver owns the linked nodes until we free the head. Check
    // the address family and size before reading the corresponding socket type.
    unsafe {
        let mut next = Some(list.as_ref());
        while let Some(info) = next {
            next = info.ai_next.as_ref();
            if info.ai_addr.is_null() {
                continue;
            }
            let len = info.ai_addrlen as usize;
            if info.ai_family == libc::AF_INET && len >= size_of::<libc::sockaddr_in>() {
                let address = info.ai_addr.cast::<libc::sockaddr_in>().read_unaligned();
                found.push(IpAddr::V4(Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr))));
            } else if info.ai_family == libc::AF_INET6 && len >= size_of::<libc::sockaddr_in6>() {
                let address = info.ai_addr.cast::<libc::sockaddr_in6>().read_unaligned();
                found.push(IpAddr::V6(Ipv6Addr::from(address.sin6_addr.s6_addr)));
            }
        }
        libc::freeaddrinfo(list.as_ptr());
    }
    Ok(found)
}

pub(super) fn getnameinfo(address: SocketAddr) -> Result<(String, String), Failure> {
    let raw = socket2::SockAddr::from(address);
    let mut host = [0u8; 1025];
    let mut service = [0u8; 32];
    // SAFETY: the address pointer and length come from one SockAddr, and each buffer's length is
    // passed with it.
    let code = unsafe {
        libc::getnameinfo(
            raw.as_ptr().cast(),
            raw.len(),
            host.as_mut_ptr().cast(),
            host.len() as _,
            service.as_mut_ptr().cast(),
            service.len() as _,
            libc::NI_NAMEREQD,
        )
    };
    if code != 0 {
        return Err(translate(code));
    }
    let text =
        |bytes: &[u8]| String::from_utf8_lossy(bytes.split(|byte| *byte == 0).next().unwrap_or(&[])).into_owned();
    Ok((text(&host), text(&service)))
}
