//! What this PC knows about its network, and whether the router answers.

use std::{
    ffi::c_void,
    mem::size_of,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpStream, ToSocketAddrs},
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS, GlobalFree, HGLOBAL},
        NetworkManagement::{
            IpHelper::{
                GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST,
                GetAdaptersAddresses, ICMP_ECHO_REPLY, IF_TYPE_SOFTWARE_LOOPBACK,
                IP_ADAPTER_ADDRESSES_LH, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
            },
            Ndis::IfOperStatusUp,
        },
        Networking::{
            WinHttp::{
                WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WinHttpGetIEProxyConfigForCurrentUser,
            },
            WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS},
        },
    },
    core::PWSTR,
};

use crate::{Ping, Proxy};

const PING_LIMIT: u32 = 1500;
const PROXY_LIMIT: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub addresses: Vec<IpAddr>,
    pub routers: Vec<IpAddr>,
    pub name_services: Vec<IpAddr>,
}

/// The ones that are connected.
pub fn adapters() -> Vec<Adapter> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    let mut size = 32 * 1024_u32;
    // The list can grow between two calls.
    for _ in 0..4 {
        // Whole u64s, because the structures in it want that alignment.
        let mut buffer = vec![0u64; (size as usize).div_ceil(size_of::<u64>())];
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: The buffer is as large as `size` says, and aligned.
        let result = unsafe {
            GetAdaptersAddresses(AF_UNSPEC.0.into(), flags, None, Some(first), &mut size)
        };
        if result == ERROR_BUFFER_OVERFLOW.0 {
            continue;
        }
        if result != ERROR_SUCCESS.0 {
            break;
        }
        // SAFETY: The call succeeded, so the buffer holds its lists, which end with null and
        // point only into the buffer. It lives until they are copied.
        return unsafe { read_adapters(first) };
    }
    Vec::new()
}

/// # Safety
/// `next` must be null or a valid list from `GetAdaptersAddresses`.
unsafe fn read_adapters(mut next: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<Adapter> {
    /// The addresses of one of the lists of an adapter.
    macro_rules! list {
        ($first:expr) => {{
            let mut all = Vec::new();
            let mut at = $first;
            while !at.is_null() {
                all.extend(address(&(*at).Address));
                at = (*at).Next;
            }
            all
        }};
    }
    let mut found = Vec::new();
    // SAFETY: Promised by the caller.
    unsafe {
        while !next.is_null() {
            let it = &*next;
            next = it.Next;
            if it.OperStatus != IfOperStatusUp || it.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            found.push(Adapter {
                name: text(it.FriendlyName),
                addresses: list!(it.FirstUnicastAddress),
                routers: list!(it.FirstGatewayAddress),
                name_services: list!(it.FirstDnsServerAddress),
            });
        }
    }
    found
}

/// # Safety
/// `text` must be null or a string that ends with a zero.
unsafe fn text(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: Promised by the caller.
    unsafe { text.to_string() }.unwrap_or_default()
}

/// # Safety
/// It must hold a null pointer or a valid address of the stated family.
unsafe fn address(from: &SOCKET_ADDRESS) -> Option<IpAddr> {
    let place = from.lpSockaddr;
    if place.is_null() {
        return None;
    }
    // SAFETY: The family says which structure it is, and all of them begin alike.
    unsafe {
        match (*place).sa_family {
            AF_INET => {
                let bytes = (*place.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr;
                Some(Ipv4Addr::from(bytes.to_ne_bytes()).into())
            }
            AF_INET6 => {
                let bytes = (*place.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte;
                Some(Ipv6Addr::from(bytes).into())
            }
            _ => None,
        }
    }
}

/// Asks the nearest router for an echo. `None` if there is no router.
pub fn ping_router(adapters: &[Adapter]) -> Option<Ping> {
    let routers = || adapters.iter().flat_map(|adapter| &adapter.routers);
    let four = routers().find_map(|router| match router {
        IpAddr::V4(four) => Some(*four),
        IpAddr::V6(_) => None,
    });
    let Some(four) = four else {
        // Reached only over IPv6, and not asked.
        return routers().next().map(|&router| Ping { router, time: None });
    };
    Some(Ping {
        router: four.into(),
        time: ping(four),
    })
}

fn ping(address: Ipv4Addr) -> Option<Duration> {
    const DATA: &[u8] = b"dash";
    /// Room for an error message, as the documentation asks.
    const MORE: usize = 8;
    let size = size_of::<ICMP_ECHO_REPLY>() + DATA.len() + MORE;
    let mut reply = vec![0u64; size.div_ceil(size_of::<u64>())];
    // SAFETY: The handle is closed below. The buffers are as large as stated, and the reply
    // is aligned for its structure, which is read only if there is at least one.
    unsafe {
        let handle = IcmpCreateFile().ok()?;
        let count = IcmpSendEcho(
            handle,
            u32::from_ne_bytes(address.octets()),
            DATA.as_ptr().cast(),
            DATA.len() as u16,
            None,
            reply.as_mut_ptr().cast::<c_void>(),
            size as u32,
            PING_LIMIT,
        );
        let answer = (count > 0).then(|| *reply.as_ptr().cast::<ICMP_ECHO_REPLY>());
        let _ = IcmpCloseHandle(handle);
        let answer = answer.filter(|answer| answer.Status == 0)?;
        Some(Duration::from_millis(answer.RoundTripTime.into()))
    }
}

/// What the user or their company has set in Windows.
pub fn proxy() -> Proxy {
    let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    // SAFETY: Fills the structure. Its strings are copied and then freed as documented.
    unsafe {
        if WinHttpGetIEProxyConfigForCurrentUser(&mut config).is_err() {
            return Proxy::default();
        }
        let take = |from: PWSTR| {
            let copy = text(from);
            if !from.is_null() {
                let _ = GlobalFree(Some(HGLOBAL(from.0.cast())));
            }
            (!copy.is_empty()).then_some(copy)
        };
        let script = take(config.lpszAutoConfigUrl).is_some();
        let fixed = take(config.lpszProxy).map(|text| first_proxy(&text));
        take(config.lpszProxyBypass);
        Proxy {
            fixed,
            automatic: config.fAutoDetect.as_bool() || script,
            script,
            reachable: None,
        }
    }
}

/// From "http=a:1;https=b:2" the one for secure sites.
fn first_proxy(text: &str) -> String {
    let mut parts = text.split([';', ' ']).filter(|part| !part.is_empty());
    let secure = parts.clone().find_map(|part| part.strip_prefix("https="));
    let one = secure.or_else(|| parts.next()).unwrap_or(text);
    let one = one.rsplit_once('=').map_or(one, |(_, address)| address);
    one.rsplit_once("://")
        .map_or(one, |(_, address)| address)
        .trim_end_matches('/')
        .to_owned()
}

pub fn reaches(proxy: &str) -> bool {
    let with_port = if proxy.contains(':') {
        proxy.to_owned()
    } else {
        format!("{proxy}:80")
    };
    let Ok(places) = with_port.to_socket_addrs() else {
        return false;
    };
    places
        .take(2)
        .any(|place| TcpStream::connect_timeout(&place, PROXY_LIMIT).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_pc_can_be_read() {
        // There may be no network where this runs. It must only not fail.
        for adapter in adapters() {
            assert!(!adapter.name.is_empty());
        }
        proxy();
        assert!(ping(Ipv4Addr::LOCALHOST).is_some());
    }

    #[test]
    fn the_proxy_for_secure_sites_is_taken() {
        assert_eq!(first_proxy("10.0.0.1:8080"), "10.0.0.1:8080");
        assert_eq!(first_proxy("http=a:1;https=b:2"), "b:2");
        assert_eq!(first_proxy("http=http://a:1/"), "a:1");
        assert!(!reaches("127.0.0.1:9"));
    }
}
