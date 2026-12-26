//! `GetAddrInfoW` and `GetNameInfoW` through Winsock, with libuv's error translation
//! (`uv__getaddrinfo_translate_error`, then `uv_translate_sys_error`).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Once;

use windows_sys::Win32::Networking::WinSock::{
    ADDRINFOW, AF_INET, AF_INET6, AF_UNSPEC, FreeAddrInfoW, GetAddrInfoW, GetNameInfoW, NI_MAXHOST, NI_MAXSERV,
    NI_NAMEREQD, SOCK_STREAM, SOCKADDR_IN, SOCKADDR_IN6, WSA_NOT_ENOUGH_MEMORY, WSADATA, WSAEAFNOSUPPORT, WSAEINTR,
    WSAEINVAL, WSAESOCKTNOSUPPORT, WSAGetLastError, WSAHOST_NOT_FOUND, WSANO_DATA, WSANO_RECOVERY, WSAStartup,
    WSATRY_AGAIN, WSATYPE_NOT_FOUND,
};

use super::Failure;

const ERROR_OUTOFMEMORY: i32 = 14;

fn translate(code: i32) -> Failure {
    Failure::Uv(match code {
        WSATRY_AGAIN => "EAI_AGAIN",
        WSAEINVAL => "EAI_BADFLAGS",
        WSANO_RECOVERY => "EAI_FAIL",
        WSAEAFNOSUPPORT => "EAI_FAMILY",
        WSA_NOT_ENOUGH_MEMORY => "EAI_MEMORY",
        WSAHOST_NOT_FOUND => "EAI_NONAME",
        WSATYPE_NOT_FOUND => "EAI_SERVICE",
        WSAESOCKTNOSUPPORT => "EAI_SOCKTYPE",
        // uv_translate_sys_error for the rest a lookup returns.
        WSANO_DATA => "ENOENT",
        ERROR_OUTOFMEMORY => "ENOMEM",
        WSAEINTR => "ECANCELED",
        _ => "UNKNOWN",
    })
}

/// Winsock must be started before the first call; libuv does it when its loop starts.
fn start_winsock() {
    static START: Once = Once::new();
    START.call_once(|| {
        // SAFETY: `data` is a writable WSADATA; a failed start shows up as an error of the lookup.
        unsafe {
            let mut data: WSADATA = std::mem::zeroed();
            WSAStartup(0x0202, &mut data);
        }
    });
}

pub(super) fn getaddrinfo(host: &str, family: u8, flags: i32) -> Result<Vec<IpAddr>, Failure> {
    start_winsock();
    let wide: Vec<u16> = host.encode_utf16().chain(std::iter::once(0)).collect();
    let hints = ADDRINFOW {
        ai_flags: flags,
        ai_family: i32::from(match family {
            4 => AF_INET,
            6 => AF_INET6,
            _ => AF_UNSPEC,
        }),
        ai_socktype: SOCK_STREAM,
        ..Default::default()
    };
    let mut list: *mut ADDRINFOW = std::ptr::null_mut();
    // SAFETY: `wide` is NUL-terminated UTF-16, the service may be null, and `list` receives a list
    // that is freed below with FreeAddrInfoW.
    let code = unsafe { GetAddrInfoW(wide.as_ptr(), std::ptr::null(), &hints, &mut list) };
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
            let len = info.ai_addrlen;
            if info.ai_family == i32::from(AF_INET) && len >= size_of::<SOCKADDR_IN>() {
                let address = info.ai_addr.cast::<SOCKADDR_IN>().read_unaligned();
                found.push(IpAddr::V4(Ipv4Addr::from(u32::from_be(address.sin_addr.S_un.S_addr))));
            } else if info.ai_family == i32::from(AF_INET6) && len >= size_of::<SOCKADDR_IN6>() {
                let address = info.ai_addr.cast::<SOCKADDR_IN6>().read_unaligned();
                found.push(IpAddr::V6(Ipv6Addr::from(address.sin6_addr.u.Byte)));
            }
        }
        FreeAddrInfoW(list.as_ptr());
    }
    Ok(found)
}

pub(super) fn getnameinfo(address: SocketAddr) -> Result<(String, String), Failure> {
    start_winsock();
    let raw = socket2::SockAddr::from(address);
    let mut host = [0u16; NI_MAXHOST as usize];
    let mut service = [0u16; NI_MAXSERV as usize];
    // SAFETY: the address pointer and length come from one SockAddr, and each buffer's length in
    // UTF-16 units is passed with it.
    let code = unsafe {
        GetNameInfoW(
            raw.as_ptr().cast(),
            raw.len(),
            host.as_mut_ptr(),
            NI_MAXHOST,
            service.as_mut_ptr(),
            NI_MAXSERV,
            NI_NAMEREQD as i32,
        )
    };
    if code != 0 {
        // SAFETY: reads this thread's last Winsock error, which GetNameInfoW just set; libuv reads the same.
        return Err(translate(unsafe { WSAGetLastError() }));
    }
    let text = |units: &[u16]| String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or(&[]));
    Ok((text(&host), text(&service)))
}
