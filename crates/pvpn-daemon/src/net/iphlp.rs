//! Thin wrappers over the Windows IP Helper API. These replace PowerShell
//! for the per-connection work: each PowerShell launch as SYSTEM costs
//! seconds, these calls take milliseconds.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use ipnet::IpNet;
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, ERROR_OBJECT_ALREADY_EXISTS, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceAliasToLuid, ConvertInterfaceLuidToAlias, CreateIpForwardEntry2,
    CreateUnicastIpAddressEntry, DeleteIpForwardEntry2, DeleteUnicastIpAddressEntry, FreeMibTable,
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST, GAA_FLAG_SKIP_UNICAST, GetAdaptersAddresses,
    GetBestRoute2, GetIfEntry2, GetIpInterfaceEntry, GetUnicastIpAddressTable,
    IP_ADAPTER_ADDRESSES_LH, InitializeIpForwardEntry, InitializeIpInterfaceEntry,
    InitializeUnicastIpAddressEntry, MIB_IF_ROW2, MIB_IPFORWARD_ROW2, MIB_IPINTERFACE_ROW,
    MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE, SetIpInterfaceEntry,
};
use windows_sys::Win32::NetworkManagement::Ndis::{IfOperStatusUp, NET_LUID_LH};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, IpDadStatePreferred, MIB_IPPROTO_NETMGMT, SOCKADDR, SOCKADDR_IN,
    SOCKADDR_IN6, SOCKADDR_INET,
};

/// Where a route is attached: an adapter, or an interface index (1 is the
/// loopback pseudo-interface, used to drop traffic).
#[derive(Clone, Copy)]
pub enum Iface {
    Luid(NET_LUID_LH),
    Index(u32),
}

fn err(op: &str, code: u32) -> std::io::Error {
    std::io::Error::other(format!(
        "{op}: {}",
        std::io::Error::from_raw_os_error(code as i32)
    ))
}

pub fn luid(alias: &str) -> Option<NET_LUID_LH> {
    let wide: Vec<u16> = alias.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is NUL-terminated; `luid` is a valid out-parameter.
    unsafe {
        let mut luid: NET_LUID_LH = std::mem::zeroed();
        (ConvertInterfaceAliasToLuid(wide.as_ptr(), &mut luid) == NO_ERROR).then_some(luid)
    }
}

fn alias(luid: &NET_LUID_LH) -> Option<String> {
    let mut buf = [0u16; 257];
    // SAFETY: `buf` holds `buf.len()` characters.
    unsafe {
        if ConvertInterfaceLuidToAlias(luid, buf.as_mut_ptr(), buf.len()) != NO_ERROR {
            return None;
        }
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16(&buf[..end]).ok()
}

fn sockaddr(ip: IpAddr) -> SOCKADDR_INET {
    // SAFETY: all-zero is a valid SOCKADDR_INET.
    let mut sa: SOCKADDR_INET = unsafe { std::mem::zeroed() };
    match ip {
        IpAddr::V4(v4) => {
            let mut sin: SOCKADDR_IN = unsafe { std::mem::zeroed() };
            sin.sin_family = AF_INET;
            sin.sin_addr.S_un.S_addr = u32::from_ne_bytes(v4.octets());
            sa.Ipv4 = sin;
        }
        IpAddr::V6(v6) => {
            let mut sin6: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
            sin6.sin6_family = AF_INET6;
            sin6.sin6_addr.u.Byte = v6.octets();
            sa.Ipv6 = sin6;
        }
    }
    sa
}

fn from_sockaddr_inet(sa: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: the family tag says which variant is live.
    unsafe {
        match sa.si_family {
            AF_INET => Some(IpAddr::V4(Ipv4Addr::from(
                sa.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes(),
            ))),
            AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from(sa.Ipv6.sin6_addr.u.Byte))),
            _ => None,
        }
    }
}

/// # Safety
/// `sa` must be null or point to a socket address of its family's size.
unsafe fn from_sockaddr(sa: *const SOCKADDR) -> Option<IpAddr> {
    if sa.is_null() {
        return None;
    }
    // SAFETY: per the contract, the family tag says how much is readable.
    unsafe {
        match (*sa).sa_family {
            AF_INET => from_sockaddr_inet(&SOCKADDR_INET {
                Ipv4: *(sa as *const SOCKADDR_IN),
            }),
            AF_INET6 => from_sockaddr_inet(&SOCKADDR_INET {
                Ipv6: *(sa as *const SOCKADDR_IN6),
            }),
            _ => None,
        }
    }
}

/// Received and sent byte counters of an adapter.
pub fn counters(luid: NET_LUID_LH) -> Option<(u64, u64)> {
    // SAFETY: plain-data struct; `row` is a valid in/out parameter.
    unsafe {
        let mut row: MIB_IF_ROW2 = std::mem::zeroed();
        row.InterfaceLuid = luid;
        (GetIfEntry2(&mut row) == NO_ERROR).then_some((row.InOctets, row.OutOctets))
    }
}

/// Makes `net` the adapter's only address of its family.
pub fn set_address(luid: NET_LUID_LH, net: IpNet) -> std::io::Result<()> {
    let family = if net.addr().is_ipv4() {
        AF_INET
    } else {
        AF_INET6
    };
    // SAFETY: the table is freed with FreeMibTable; rows are only read.
    unsafe {
        let mut table: *mut MIB_UNICASTIPADDRESS_TABLE = std::ptr::null_mut();
        if GetUnicastIpAddressTable(family, &mut table) == NO_ERROR && !table.is_null() {
            let rows =
                std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            for row in rows {
                if row.InterfaceLuid.Value == luid.Value
                    && from_sockaddr_inet(&row.Address) != Some(net.addr())
                {
                    DeleteUnicastIpAddressEntry(row);
                }
            }
            FreeMibTable(table as *const _);
        }
        let mut row: MIB_UNICASTIPADDRESS_ROW = std::mem::zeroed();
        InitializeUnicastIpAddressEntry(&mut row);
        row.InterfaceLuid = luid;
        row.Address = sockaddr(net.addr());
        row.OnLinkPrefixLength = net.prefix_len();
        row.DadState = IpDadStatePreferred;
        match CreateUnicastIpAddressEntry(&row) {
            NO_ERROR | ERROR_OBJECT_ALREADY_EXISTS => Ok(()),
            e => Err(err("add address", e)),
        }
    }
}

pub fn set_mtu(luid: NET_LUID_LH, ipv6: bool, mtu: u32) -> std::io::Result<()> {
    // SAFETY: plain-data struct initialised by the API before use.
    unsafe {
        let mut row: MIB_IPINTERFACE_ROW = std::mem::zeroed();
        InitializeIpInterfaceEntry(&mut row);
        row.Family = if ipv6 { AF_INET6 } else { AF_INET };
        row.InterfaceLuid = luid;
        let e = GetIpInterfaceEntry(&mut row);
        if e != NO_ERROR {
            return Err(err("read interface", e));
        }
        row.NlMtu = mtu;
        // Required by SetIpInterfaceEntry for IPv4.
        row.SitePrefixLength = 0;
        match SetIpInterfaceEntry(&mut row) {
            NO_ERROR => Ok(()),
            e => Err(err("set mtu", e)),
        }
    }
}

fn route_row(iface: Iface, net: IpNet) -> MIB_IPFORWARD_ROW2 {
    // SAFETY: plain-data struct initialised by the API before use.
    unsafe {
        let mut row: MIB_IPFORWARD_ROW2 = std::mem::zeroed();
        InitializeIpForwardEntry(&mut row);
        match iface {
            Iface::Luid(l) => row.InterfaceLuid = l,
            Iface::Index(i) => row.InterfaceIndex = i,
        }
        row.DestinationPrefix.Prefix = sockaddr(net.network());
        row.DestinationPrefix.PrefixLength = net.prefix_len();
        let unspecified = if net.addr().is_ipv4() {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        } else {
            IpAddr::V6(Ipv6Addr::UNSPECIFIED)
        };
        row.NextHop = sockaddr(unspecified);
        row.Metric = 1;
        row.Protocol = MIB_IPPROTO_NETMGMT;
        row
    }
}

/// Adds an on-link route in the active (non-persistent) store.
pub fn add_route(iface: Iface, net: IpNet) -> std::io::Result<()> {
    let row = route_row(iface, net);
    // SAFETY: `row` is fully initialised.
    match unsafe { CreateIpForwardEntry2(&row) } {
        NO_ERROR | ERROR_OBJECT_ALREADY_EXISTS => Ok(()),
        e => Err(err(&format!("add route {net}"), e)),
    }
}

pub fn delete_route(iface: Iface, net: IpNet) -> std::io::Result<()> {
    let row = route_row(iface, net);
    // SAFETY: `row` is fully initialised.
    match unsafe { DeleteIpForwardEntry2(&row) } {
        NO_ERROR | ERROR_NOT_FOUND => Ok(()),
        e => Err(err(&format!("delete route {net}"), e)),
    }
}

/// Alias of the adapter the system would use to reach `dest`.
pub fn best_route_alias(dest: IpAddr) -> Option<String> {
    let dst = sockaddr(dest);
    // SAFETY: valid in/out parameters; a null LUID means "any interface".
    unsafe {
        let mut route: MIB_IPFORWARD_ROW2 = std::mem::zeroed();
        let mut src: SOCKADDR_INET = std::mem::zeroed();
        if GetBestRoute2(
            std::ptr::null(),
            0,
            std::ptr::null(),
            &dst,
            0,
            &mut route,
            &mut src,
        ) != NO_ERROR
        {
            return None;
        }
        alias(&route.InterfaceLuid)
    }
}

/// DNS servers of the adapters that are up, except `exclude`.
pub fn dns_servers(exclude: Option<&str>) -> Vec<IpAddr> {
    let flags = GAA_FLAG_SKIP_UNICAST | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u64> = Vec::new();
    let mut ok = false;
    for _ in 0..3 {
        buf = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: `buf` is `size` bytes, 8-byte aligned.
        let r = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                flags,
                std::ptr::null(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            )
        };
        match r {
            NO_ERROR => {
                ok = true;
                break;
            }
            windows_sys::Win32::Foundation::ERROR_BUFFER_OVERFLOW => continue,
            _ => return Vec::new(),
        }
    }
    if !ok {
        return Vec::new();
    }
    let mut out = Vec::new();
    // SAFETY: the API filled `buf` with a linked list that lives inside it.
    unsafe {
        let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !a.is_null() {
            let ad = &*a;
            let name = if ad.FriendlyName.is_null() {
                String::new()
            } else {
                let mut n = 0;
                while *ad.FriendlyName.add(n) != 0 {
                    n += 1;
                }
                String::from_utf16_lossy(std::slice::from_raw_parts(ad.FriendlyName, n))
            };
            if ad.OperStatus == IfOperStatusUp && Some(name.as_str()) != exclude {
                let mut d = ad.FirstDnsServerAddress;
                while !d.is_null() {
                    if let Some(ip) = from_sockaddr((*d).Address.lpSockaddr) {
                        out.push(ip);
                    }
                    d = (*d).Next;
                }
            }
            a = ad.Next;
        }
    }
    out
}
