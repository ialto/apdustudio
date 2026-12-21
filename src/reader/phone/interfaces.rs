// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The PC's addresses a phone on the same Wi-Fi reaches: those of its Wi-Fi and Ethernet
//! adapters that are up, local IPv4 ones only (RFC 1918, 169.254/16: protocol version 1 is
//! IPv4 only). ApduStudio listens there and nowhere else, and the pairing's code carries them,
//! four at most, the default route's first.
//!
//! What the system says of each adapter decides (`choose`, a pure function): on Windows its
//! type, its tunnel type (`GetAdaptersAddresses`), whether it is hardware (`GetIfEntry2`) and
//! its default routes (`GetIpForwardTable2`); on Unix its name and its flags, and on Linux its
//! type and its device in `/sys/class/net` and its default routes in `/proc/net/route` (macOS
//! and the BSDs have neither: the name decides, and the address the PC sends from towards the
//! internet orders the addresses, never choosing them). A VPN's
//! tunnel, an overlay network's, a virtual machine's or a container's adapter never listens.
//! Nor does an Ethernet adapter that isn't hardware (a Hyper-V or WSL virtual switch's, a Linux
//! bridge), unless no Wi-Fi adapter and no hardware Ethernet one has a local address and it
//! holds the PC's default route. A TAP-based VPN's adapter passes as Ethernet all the same: its
//! name, which the Phones dialog shows, gives it away.

use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

/// What an adapter is, as the system says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ethernet,
    WiFi,
    /// A tunnel: a VPN's, an overlay network's (Windows' type 131 or a tunnel type; tun, wg...).
    Tunnel,
    /// A dial-up or point-to-point link (PPP).
    PointToPoint,
    Loopback,
    /// A software adapter: a VPN's, a virtual machine's or a container's (Windows' type 53;
    /// docker, veth, virbr...).
    Virtual,
    /// Anything else, by the system's number (0: none known).
    Other(u32),
}

impl Kind {
    /// Why an adapter of this kind doesn't listen; None for Wi-Fi and Ethernet.
    fn left_out(self) -> Option<String> {
        Some(match self {
            Kind::Ethernet | Kind::WiFi => return None,
            Kind::Tunnel => "a tunnel, a VPN's".into(),
            Kind::PointToPoint => "a point-to-point link".into(),
            Kind::Loopback => "the loopback".into(),
            Kind::Virtual => "a VPN's or a virtual machine's adapter".into(),
            Kind::Other(0) => "neither Wi-Fi nor Ethernet".into(),
            Kind::Other(n) => format!("neither Wi-Fi nor Ethernet (type {n})"),
        })
    }
}

/// An adapter, as the system lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    /// Its name for the person: "Wi-Fi", "Ethernet 2", "wlan0".
    pub name: String,
    pub kind: Kind,
    /// Up, and connected.
    pub up: bool,
    /// A physical adapter, as the system says: Windows' `HardwareInterface`, false for a
    /// virtual switch's adapter; on Linux, a device behind it in `/sys/class/net`, which a
    /// bridge or a veth hasn't. Where the system doesn't say (macOS, the BSDs): true, and the
    /// name and the type decide.
    pub hardware: bool,
    /// The metric of the IPv4 default route (0.0.0.0/0) through it, the lowest if several
    /// (Windows: the route's plus the adapter's); None when none goes through it. A VPN's two
    /// /1 routes aren't default routes.
    pub default_route: Option<u32>,
    pub addresses: Vec<IpAddr>,
}

/// An address ApduStudio listens on, with its adapter's name: "Wi-Fi 192.168.1.20".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local {
    pub interface: String,
    pub ip: IpAddr,
}

impl fmt::Display for Local {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.interface, self.ip)
    }
}

/// The most addresses the pairing's code carries, and ApduStudio listens on.
pub const MAX_ADDRESSES: usize = 4;

/// Whether ApduStudio listens on an address of a Wi-Fi or an Ethernet adapter: a local IPv4
/// address (`listener::is_local`: RFC 1918, 169.254/16). Not a public address, nor an IPv6
/// one: protocol version 1 is IPv4 only.
pub fn private(ip: IpAddr) -> bool {
    ip.is_ipv4() && super::listener::is_local(ip)
}

/// Why an Ethernet adapter that isn't hardware is left out: on Windows, its `HardwareInterface`
/// isn't set, or couldn't be read; on Linux, no device is behind it.
const NOT_HARDWARE: &str = if cfg!(windows) {
    "Windows doesn't say it is a hardware adapter"
} else {
    "not a hardware adapter (no device behind it)"
};

/// The addresses to listen on among `adapters`, `MAX_ADDRESSES` at most: the local IPv4
/// addresses of the Wi-Fi and Ethernet adapters that are up. An Ethernet adapter that isn't
/// hardware counts only when no Wi-Fi adapter (the PC's hotspot included) and no hardware
/// Ethernet adapter does, and only if it holds the PC's default route: the 0.0.0.0/0 route of
/// the lowest metric. The private addresses come first, by their adapter's default route (the
/// PC's first, then by metric, then the adapters without one), the link-local ones after.
/// `source`, the address the PC sends from towards the internet where the route table isn't
/// read (`source_address`), comes first among its kind; it never makes an adapter count. None:
/// why, for the person.
pub fn choose(adapters: &[Adapter], source: Option<IpAddr>) -> Result<Vec<Local>, String> {
    let locals = |a: &Adapter| -> Vec<IpAddr> {
        a.addresses
            .iter()
            .copied()
            .filter(|ip| private(*ip))
            .collect()
    };
    // A network the phone may be on: a Wi-Fi adapter's, hardware or not (the PC's hotspot), or
    // a hardware Ethernet adapter's.
    let network = adapters.iter().any(|a| {
        a.up && !locals(a).is_empty()
            && (a.kind == Kind::WiFi || (a.kind == Kind::Ethernet && a.hardware))
    });
    // The PC's default route: the adapter holding the 0.0.0.0/0 route of the lowest metric.
    let route = adapters
        .iter()
        .enumerate()
        .filter(|(_, a)| a.up)
        .filter_map(|(i, a)| a.default_route.map(|metric| (i, metric)))
        .min_by_key(|(_, metric)| *metric)
        .map(|(i, _)| i);
    let mut kept: Vec<(bool, bool, u32, Local)> = Vec::new();
    let mut left: Vec<String> = Vec::new();
    for (i, a) in adapters.iter().enumerate() {
        let private = locals(a);
        if !a.up {
            if a.kind.left_out().is_none() {
                left.push(format!("{}, not connected", a.name));
            }
            continue;
        }
        if let Some(why) = a.kind.left_out() {
            if !private.is_empty() {
                left.push(format!("{}, {why}", a.name));
            }
            continue;
        }
        if private.is_empty() {
            if !a.addresses.is_empty() {
                left.push(format!("{}, no local IPv4 address", a.name));
            }
            continue;
        }
        // An Ethernet adapter that isn't hardware is a virtual switch's or a bridge's: it
        // reaches the PC's virtual machines or containers, not the phone's network. Unless no
        // other adapter reaches a network and it holds the default route: with Hyper-V's
        // External switch, or a Linux bridge, the PC's own address on the network is on it.
        if a.kind == Kind::Ethernet && !a.hardware && (network || route != Some(i)) {
            left.push(format!("{}, {NOT_HARDWARE}", a.name));
            continue;
        }
        let metric = a.default_route.unwrap_or(u32::MAX);
        for ip in private {
            if kept.iter().any(|(_, _, _, l)| l.ip == ip) {
                continue;
            }
            let link_local = matches!(ip, IpAddr::V4(v4) if v4.is_link_local());
            let local = Local {
                interface: a.name.clone(),
                ip,
            };
            kept.push((link_local, Some(ip) != source, metric, local));
        }
    }
    if kept.is_empty() {
        let left = if left.is_empty() {
            String::new()
        } else {
            format!(" (left out: {})", left.join("; "))
        };
        return Err(format!(
            "No Wi-Fi or Ethernet adapter of this PC has a local IPv4 address for a phone to \
             reach{left}. ApduStudio listens for phones on the Wi-Fi or the Ethernet network \
             only: connect this PC to the phone's network, then listen again."
        ));
    }
    kept.sort_by_key(|(link_local, other, metric, _)| (*link_local, *other, *metric));
    kept.truncate(MAX_ADDRESSES);
    Ok(kept.into_iter().map(|(_, _, _, l)| l).collect())
}

/// Windows: an adapter's kind from its type (`IfType`) and its tunnel type.
pub fn windows_kind(if_type: u32, tunnel_type: i32) -> Kind {
    if tunnel_type != 0 {
        return Kind::Tunnel;
    }
    match if_type {
        6 => Kind::Ethernet,
        71 => Kind::WiFi,
        131 => Kind::Tunnel,
        23 => Kind::PointToPoint,
        24 => Kind::Loopback,
        53 => Kind::Virtual,
        n => Kind::Other(n),
    }
}

/// Names a tunnel takes on Unix: tun and tap devices, WireGuard, Tailscale, ZeroTier, IPsec,
/// macOS's utun.
const TUNNELS: [&str; 7] = ["tun", "tap", "wg", "tailscale", "zt", "ipsec", "utun"];

/// Names of virtual adapters on Unix: containers', virtual machines' and their bridges (on
/// macOS, where only the name tells: VMware's vmnet, Parallels' vnic, the vmnet framework's
/// vmenet, the fake Ethernet feth), and macOS's own (AirDrop's awdl and llw, anpi, Internet
/// sharing's bridge).
const VIRTUALS: [&str; 16] = [
    "docker", "veth", "virbr", "br-", "vmnet", "vboxnet", "lxcbr", "lxdbr", "podman", "cni",
    "vnic", "vmenet", "feth", "awdl", "llw", "anpi",
];

/// Unix: an interface's kind from its name, its flags and, on Linux, its type in
/// `/sys/class/net/<name>/type` (1 for Ethernet and Wi-Fi alike; `wireless` says which). Where
/// there is no such file (macOS, the BSDs), the `en` interfaces are the Ethernet and the Wi-Fi.
pub fn unix_kind(
    name: &str,
    loopback: bool,
    point_to_point: bool,
    sys_type: Option<u32>,
    wireless: bool,
) -> Kind {
    let named = |list: &[&str]| list.iter().any(|p| name.starts_with(p));
    if loopback {
        Kind::Loopback
    } else if named(&TUNNELS) {
        Kind::Tunnel
    } else if named(&VIRTUALS) || name.starts_with("bridge") {
        Kind::Virtual
    } else if point_to_point || name.starts_with("ppp") {
        Kind::PointToPoint
    } else {
        match sys_type {
            Some(1) if wireless => Kind::WiFi,
            Some(1) => Kind::Ethernet,
            Some(772) => Kind::Loopback,
            Some(512) => Kind::PointToPoint,
            Some(65534 | 768 | 769 | 776 | 778) => Kind::Tunnel,
            Some(n) => Kind::Other(n),
            None if name.starts_with("en") => Kind::Ethernet,
            None => Kind::Other(0),
        }
    }
}

/// The addresses to listen on, this PC's (`choose` over `adapters`).
pub fn local() -> Result<Vec<Local>, String> {
    let adapters =
        adapters().map_err(|e| format!("ApduStudio can't list this PC's network adapters: {e}"))?;
    // Windows and Linux give their default routes; elsewhere the source address orders.
    let source = if cfg!(any(windows, target_os = "linux")) {
        None
    } else {
        source_address()
    };
    choose(&adapters, source)
}

/// The address this PC sends from towards the internet. Nothing is sent: a UDP socket
/// "connected" to a documentation address (RFC 5737) only picks its route. It orders the
/// addresses where the route table isn't read (macOS, the BSDs), never choosing them: a VPN's
/// two /1 routes make it the tunnel's, which no address kept is.
fn source_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    socket.local_addr().ok().map(|a| a.ip())
}

/// This PC's adapters, from `GetAdaptersAddresses`: each with its friendly name, its type, its
/// unicast addresses in use (not tentative or deprecated ones), whether it is hardware and the
/// metric of its default route.
#[cfg(windows)]
pub fn adapters() -> io::Result<Vec<Adapter>> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{IpDadStatePreferred, AF_UNSPEC};

    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buffer: Vec<u64> = Vec::new();
    let mut done = false;
    // The list may grow between the call that sizes it and the one that fills it: three tries.
    for _ in 0..3 {
        // u64s: aligned for the structures the call writes.
        buffer = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer holds `size` bytes, aligned for IP_ADAPTER_ADDRESSES_LH; the call
        // writes no more, and says in `size` how many it needs when they aren't enough.
        let r = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_UNSPEC),
                flags,
                std::ptr::null(),
                buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
                &mut size,
            )
        };
        match r {
            NO_ERROR => {
                done = true;
                break;
            }
            ERROR_NO_DATA => return Ok(Vec::new()),
            ERROR_BUFFER_OVERFLOW => continue,
            e => return Err(io::Error::from_raw_os_error(e as i32)),
        }
    }
    if !done {
        return Err(io::Error::other("the list of adapters kept changing"));
    }
    let routes = forward_default_routes();
    let mut out = Vec::new();
    let mut next = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while !next.is_null() {
        // SAFETY: a list the call wrote in `buffer`, which lives until the end of this
        // function; each link points to the next or is null.
        let a = unsafe { &*next };
        let mut addresses = Vec::new();
        let mut u = a.FirstUnicastAddress;
        while !u.is_null() {
            // SAFETY: the adapter's list of unicast addresses, in `buffer` too.
            let ua = unsafe { &*u };
            if ua.DadState == IpDadStatePreferred {
                // SAFETY: the address and its length, as the call wrote them.
                let ip = unsafe {
                    socket_ip(
                        ua.Address.lpSockaddr.cast::<u8>(),
                        ua.Address.iSockaddrLength,
                    )
                };
                addresses.extend(ip);
            }
            u = ua.Next;
        }
        out.push(Adapter {
            // SAFETY: a string the call wrote in `buffer`, ended by a 0.
            name: unsafe { wide(a.FriendlyName) },
            kind: windows_kind(a.IfType, a.TunnelType),
            up: a.OperStatus == IfOperStatusUp,
            hardware: hardware(a.Luid),
            default_route: routes
                .iter()
                // SAFETY: a LUID is a 64-bit number, whichever way the union reads it.
                .filter(|(luid, _)| *luid == unsafe { a.Luid.Value })
                .map(|(_, metric)| metric.saturating_add(a.Ipv4Metric))
                .min(),
            addresses,
        });
        next = a.Next;
    }
    Ok(out)
}

/// Whether Windows calls an adapter hardware: `MIB_IF_ROW2`'s `HardwareInterface`, the first
/// bit of its flags. A virtual switch's adapter isn't. Not known: no.
#[cfg(windows)]
fn hardware(luid: windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH) -> bool {
    use windows_sys::Win32::Foundation::NO_ERROR;
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetIfEntry2, MIB_IF_ROW2};
    // SAFETY: MIB_IF_ROW2 holds numbers and arrays only, valid when zeroed; GetIfEntry2 reads
    // the row's LUID and fills the rest, writing no more than the row.
    unsafe {
        let mut row: MIB_IF_ROW2 = std::mem::zeroed();
        row.InterfaceLuid = luid;
        GetIfEntry2(&mut row) == NO_ERROR && row.InterfaceAndOperStatusFlags._bitfield & 1 != 0
    }
}

/// Windows: the IPv4 default routes (0.0.0.0/0), each its adapter's LUID and its own metric (the
/// adapter's metric adds to it). None when the table can't be read: then no virtual switch
/// listens.
#[cfg(windows)]
fn forward_default_routes() -> Vec<(u64, u32)> {
    use windows_sys::Win32::Foundation::NO_ERROR;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIpForwardTable2, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;

    let mut table: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
    // SAFETY: the call allocates the table and points `table` at it; it is freed below.
    if unsafe { GetIpForwardTable2(AF_INET, &mut table) } != NO_ERROR || table.is_null() {
        return Vec::new();
    }
    // SAFETY: the table as the call wrote it: its number of rows, then the rows, alive until
    // FreeMibTable.
    let rows = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IPFORWARD_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    let routes = rows
        .iter()
        .filter(|r| r.DestinationPrefix.PrefixLength == 0)
        // SAFETY: a LUID is a 64-bit number, whichever way the union reads it.
        .map(|r| (unsafe { r.InterfaceLuid.Value }, r.Metric))
        .collect();
    // SAFETY: the table the call allocated, freed once, its rows no longer used.
    unsafe { FreeMibTable(table.cast()) };
    routes
}

/// A string of UTF-16 units ended by a 0.
///
/// # Safety
/// `p` is null or points to such a string.
#[cfg(windows)]
unsafe fn wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0;
    // SAFETY: the caller's: the string ends with a 0.
    unsafe {
        while *p.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}

/// The IP address of a Windows SOCKADDR: the family's two bytes first, then for IPv4 the port
/// and the address, for IPv6 the port, the flow and the address.
///
/// # Safety
/// `p` is null or points to `len` bytes.
#[cfg(windows)]
unsafe fn socket_ip(p: *const u8, len: i32) -> Option<IpAddr> {
    if p.is_null() || len < 2 {
        return None;
    }
    // SAFETY: the caller's.
    let b = unsafe { std::slice::from_raw_parts(p, len as usize) };
    match u16::from_ne_bytes([b[0], b[1]]) {
        2 if b.len() >= 8 => Some(IpAddr::from([b[4], b[5], b[6], b[7]])),
        23 if b.len() >= 24 => {
            let mut v6 = [0u8; 16];
            v6.copy_from_slice(&b[8..24]);
            Some(IpAddr::from(v6))
        }
        _ => None,
    }
}

/// This PC's interfaces, from `getifaddrs`: each with its name, its kind and its addresses,
/// and on Linux whether it is hardware and its default routes (`unix_adapter`).
#[cfg(unix)]
pub fn adapters() -> io::Result<Vec<Adapter>> {
    use std::ffi::CStr;
    let routes = std::fs::read_to_string("/proc/net/route")
        .map(|text| proc_default_routes(&text))
        .unwrap_or_default();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list` with a list it allocates, freed below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut out: Vec<Adapter> = Vec::new();
    let mut next = list;
    while !next.is_null() {
        // SAFETY: an entry of the list, alive until freeifaddrs.
        let ifa = unsafe { &*next };
        next = ifa.ifa_next;
        if ifa.ifa_name.is_null() {
            continue;
        }
        // SAFETY: the interface's name, ended by a 0.
        let name = unsafe { CStr::from_ptr(ifa.ifa_name) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: the entry's address, null or a sockaddr of its family.
        let ip = unsafe { sockaddr_ip(ifa.ifa_addr) };
        let i = match out.iter().position(|a| a.name == name) {
            Some(i) => i,
            None => {
                let flag = |f: libc::c_int| ifa.ifa_flags & (f as libc::c_uint) != 0;
                out.push(unix_adapter(
                    std::path::Path::new("/sys/class/net"),
                    &name,
                    flag(libc::IFF_LOOPBACK),
                    flag(libc::IFF_POINTOPOINT),
                    flag(libc::IFF_UP) && flag(libc::IFF_RUNNING),
                    &routes,
                ));
                out.len() - 1
            }
        };
        out[i].addresses.extend(ip);
    }
    // SAFETY: the list getifaddrs gave, freed once.
    unsafe { libc::freeifaddrs(list) };
    Ok(out)
}

/// Unix: an interface, with no address yet, from its name, its flags, what `sys` (Linux's
/// `/sys/class/net`) says of it and the default routes (`proc_default_routes`). An alias
/// ("eth0:1") is its interface's. Where there is no such tree (macOS, the BSDs), the name and
/// the type decide, and the interface counts as hardware.
#[cfg(any(unix, test))]
fn unix_adapter(
    sys: &std::path::Path,
    name: &str,
    loopback: bool,
    point_to_point: bool,
    up: bool,
    routes: &[(String, u32)],
) -> Adapter {
    let base = name.split(':').next().unwrap_or(name);
    let dir = sys.join(base);
    let sys_type = std::fs::read_to_string(dir.join("type"))
        .ok()
        .and_then(|t| t.trim().parse().ok());
    let wireless = dir.join("wireless").exists() || dir.join("phy80211").exists();
    Adapter {
        name: name.into(),
        kind: unix_kind(name, loopback, point_to_point, sys_type, wireless),
        up,
        // A physical interface has its device there; a bridge, a veth or a dummy has none.
        hardware: !dir.exists() || dir.join("device").exists(),
        default_route: routes
            .iter()
            .filter(|(interface, _)| interface == base)
            .map(|(_, metric)| *metric)
            .min(),
        addresses: Vec::new(),
    }
}

/// Linux: the IPv4 default routes in `/proc/net/route`'s text, each its interface and its
/// metric: the routes up (flag 1) to 0.0.0.0 with the mask 0.0.0.0. The two /1 routes a VPN
/// adds to take the traffic (OpenVPN's def1) aren't among them.
#[cfg(any(unix, test))]
fn proc_default_routes(text: &str) -> Vec<(String, u32)> {
    // Iface Destination Gateway Flags RefCnt Use Metric Mask MTU Window IRTT
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let flags = u32::from_str_radix(f.get(3)?, 16).ok()?;
            let default = f[1] == "00000000" && f.get(7) == Some(&"00000000") && flags & 1 != 0;
            default.then(|| Some((f[0].to_string(), f[6].parse().ok()?)))?
        })
        .collect()
}

/// The IP address of a sockaddr, for IPv4 and IPv6.
///
/// # Safety
/// `sa` is null or points to a sockaddr of the size its family says.
#[cfg(unix)]
unsafe fn sockaddr_ip(sa: *const libc::sockaddr) -> Option<IpAddr> {
    use std::net::{Ipv4Addr, Ipv6Addr};
    if sa.is_null() {
        return None;
    }
    // SAFETY: the caller's.
    unsafe {
        match i32::from((*sa).sa_family) {
            libc::AF_INET => {
                let s = &*sa.cast::<libc::sockaddr_in>();
                Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(s.sin_addr.s_addr))))
            }
            libc::AF_INET6 => {
                let s = &*sa.cast::<libc::sockaddr_in6>();
                Some(IpAddr::V6(Ipv6Addr::from(s.sin6_addr.s6_addr)))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn adapter(name: &str, kind: Kind, up: bool, addresses: &[&str]) -> Adapter {
        Adapter {
            name: name.into(),
            kind,
            up,
            hardware: true,
            default_route: None,
            addresses: addresses.iter().map(|a| ip(a)).collect(),
        }
    }

    /// An adapter holding a default route of this metric.
    fn routed(a: Adapter, metric: u32) -> Adapter {
        Adapter {
            default_route: Some(metric),
            ..a
        }
    }

    fn shown(kept: &[Local]) -> Vec<String> {
        kept.iter().map(Local::to_string).collect()
    }

    /// An Ethernet adapter Windows doesn't call hardware: a virtual switch's.
    fn switch(name: &str, addresses: &[&str]) -> Adapter {
        Adapter {
            hardware: false,
            ..adapter(name, windows_kind(6, 0), true, addresses)
        }
    }

    /// A made-up PC: its Wi-Fi and a second Ethernet listen, the default route's first; the
    /// VPN's tunnel, the overlay network's adapter, the dial-up link, the loopback, the
    /// virtual switch's adapter, the unplugged Ethernet and the public addresses don't.
    #[test]
    fn only_the_wi_fi_and_ethernet_private_addresses_are_kept_the_route_s_first() {
        let mut pc = [
            adapter("Ethernet", Kind::Ethernet, false, &["192.168.7.2"]),
            adapter(
                "Overlay",
                Kind::Virtual,
                true,
                &["100.71.8.9", "fd7a:115c:a1e0::9"],
            ),
            adapter(
                "Office VPN",
                windows_kind(6, 14),
                true,
                &["10.200.0.7", "fd00:aa::7"],
            ),
            adapter("Dial-up", Kind::PointToPoint, true, &["10.64.0.2"]),
            adapter(
                "Loopback Pseudo-Interface 1",
                Kind::Loopback,
                true,
                &["127.0.0.1", "::1"],
            ),
            switch("vEthernet (Default Switch)", &["172.20.16.1", "fe80::1"]),
            adapter("Ethernet 2", windows_kind(6, 0), true, &["10.9.8.7"]),
            routed(
                adapter(
                    "Wi-Fi",
                    windows_kind(71, 0),
                    true,
                    &["fe80::5", "2001:db8::5", "fd12:3456::5", "192.168.1.20"],
                ),
                50,
            ),
        ];
        let kept = choose(&pc, None).unwrap();
        assert_eq!(shown(&kept), ["Wi-Fi 192.168.1.20", "Ethernet 2 10.9.8.7"]);
        // Through a full-tunnel VPN, the default route is the tunnel's: the tunnel never
        // listens, the Wi-Fi does, first still.
        pc[2] = routed(pc[2].clone(), 1);
        let kept = choose(&pc, None).unwrap();
        assert_eq!(shown(&kept), ["Wi-Fi 192.168.1.20", "Ethernet 2 10.9.8.7"]);
    }

    /// An Ethernet adapter that isn't hardware listens only when no Wi-Fi adapter and no
    /// hardware Ethernet one has a local address, and only if it holds the PC's default route (the 0.0.0.0/0 route of the lowest
    /// metric): with an External switch, the PC's own address on the network is on its adapter.
    #[test]
    fn a_virtual_switch_listens_only_alone_and_with_the_default_route() {
        let external = routed(switch("vEthernet (External)", &["192.168.1.30"]), 25);
        let wsl = switch("vEthernet (WSL)", &["172.29.64.1"]);
        let kept = choose(&[wsl.clone(), external.clone()], None).unwrap();
        assert_eq!(shown(&kept), ["vEthernet (External) 192.168.1.30"]);
        let e = choose(std::slice::from_ref(&wsl), None).unwrap_err();
        assert!(
            e.contains(&format!("(left out: vEthernet (WSL), {NOT_HARDWARE})")),
            "{e}"
        );
        // A default route of a higher metric isn't the PC's.
        let second = routed(switch("vEthernet (Second)", &["10.1.1.5"]), 75);
        let kept = choose(&[second, external.clone()], None).unwrap();
        assert_eq!(shown(&kept), ["vEthernet (External) 192.168.1.30"]);
        // A hardware Wi-Fi with a local address: no virtual switch listens.
        let wifi = adapter("Wi-Fi", Kind::WiFi, true, &["192.168.1.20"]);
        let kept = choose(&[external.clone(), wifi], None).unwrap();
        assert_eq!(shown(&kept), ["Wi-Fi 192.168.1.20"]);
        // Nor when a VPN's tunnel holds the default route.
        let vpn = routed(
            adapter("Office VPN", Kind::Tunnel, true, &["10.200.0.7"]),
            1,
        );
        assert!(choose(&[external.clone(), vpn], None).is_err());
        // Wi-Fi is Wi-Fi, hardware or not (the PC's mobile hotspot).
        let hotspot = Adapter {
            hardware: false,
            ..adapter(
                "Local Area Connection* 2",
                Kind::WiFi,
                true,
                &["192.168.137.1"],
            )
        };
        assert_eq!(
            choose(std::slice::from_ref(&hotspot), None).unwrap().len(),
            1
        );
        // ...and keeps a virtual switch out like any Wi-Fi.
        let kept = choose(&[external, hotspot], None).unwrap();
        assert_eq!(shown(&kept), ["Local Area Connection* 2 192.168.137.1"]);
    }

    /// Where the route table isn't read (macOS), the address the PC sends from comes first; it
    /// never makes an adapter count: a tunnel's or a virtual machine's host-only adapter's.
    #[test]
    fn the_source_address_orders_but_never_chooses() {
        let mac = |name: &str, addresses: &[&str]| Adapter {
            addresses: addresses.iter().map(|a| ip(a)).collect(),
            ..unix_adapter(
                std::path::Path::new("/no/such/tree"),
                name,
                false,
                false,
                true,
                &[],
            )
        };
        let pc = [
            mac("en1", &["10.0.0.5"]),
            mac("en0", &["192.168.1.20"]),
            mac("utun3", &["10.200.0.7"]),
            mac("vnic0", &["10.211.55.2"]),
        ];
        let kept = choose(&pc, Some(ip("192.168.1.20"))).unwrap();
        assert_eq!(shown(&kept), ["en0 192.168.1.20", "en1 10.0.0.5"]);
        for source in [None, Some(ip("10.200.0.7")), Some(ip("10.211.55.2"))] {
            let kept = choose(&pc, source).unwrap();
            assert_eq!(
                shown(&kept),
                ["en1 10.0.0.5", "en0 192.168.1.20"],
                "{source:?}"
            );
        }
    }

    /// Linux: an interface without a device behind it in /sys/class/net (a bridge, a veth)
    /// isn't hardware; the default routes come from /proc/net/route, without the two /1 routes
    /// of a VPN (OpenVPN's def1). Over a made-up tree and route file.
    #[test]
    fn linux_devices_and_default_routes() {
        let sys = std::env::temp_dir().join(format!("apdu-studio-sysfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&sys);
        for (name, inside) in [
            ("enp3s0", &["device"][..]),
            ("wlp2s0", &["device", "wireless"][..]),
            ("br0", &[][..]),
        ] {
            let dir = sys.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("type"), "1\n").unwrap();
            for entry in inside {
                std::fs::create_dir_all(dir.join(entry)).unwrap();
            }
        }
        let routes = proc_default_routes(
            "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
             tun0\t00000000\t0100080A\t0003\t0\t0\t0\t00000080\t0\t0\t0\n\
             tun0\t00000080\t0100080A\t0003\t0\t0\t0\t00000080\t0\t0\t0\n\
             br0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
             wlp2s0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
             wlp2s0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n\
             eth9\t00000000\t0101A8C0\t0002\t0\t0\t5\t00000000\t0\t0\t0\n",
        );
        assert_eq!(
            routes,
            [("br0".to_string(), 100), ("wlp2s0".to_string(), 600)]
        );
        let at = |name: &str, addresses: &[&str]| Adapter {
            addresses: addresses.iter().map(|a| ip(a)).collect(),
            ..unix_adapter(&sys, name, false, false, true, &routes)
        };
        let wired = at("enp3s0", &[]);
        assert_eq!(
            (wired.kind, wired.hardware, wired.default_route),
            (Kind::Ethernet, true, None)
        );
        let wifi = at("wlp2s0", &["192.168.1.20"]);
        assert_eq!(
            (wifi.kind, wifi.hardware, wifi.default_route),
            (Kind::WiFi, true, Some(600))
        );
        let bridge = at("br0", &["192.168.1.30"]);
        assert_eq!(
            (bridge.kind, bridge.hardware, bridge.default_route),
            (Kind::Ethernet, false, Some(100))
        );
        assert_eq!(at("br0:1", &[]).default_route, Some(100), "an alias");
        // A host whose network is on its bridge: the bridge listens, alone; with the Wi-Fi
        // up too, the Wi-Fi only.
        let kept = choose(std::slice::from_ref(&bridge), None).unwrap();
        assert_eq!(shown(&kept), ["br0 192.168.1.30"]);
        let kept = choose(&[bridge, wifi], None).unwrap();
        assert_eq!(shown(&kept), ["wlp2s0 192.168.1.20"]);
        // No such tree (macOS, the BSDs): the name and the type decide, as hardware.
        let mac = unix_adapter(&sys.join("none"), "en0", false, false, true, &[]);
        assert_eq!((mac.kind, mac.hardware), (Kind::Ethernet, true));
        std::fs::remove_dir_all(&sys).unwrap();
    }

    /// Nothing kept: it says why, naming what was left out, and nothing listens.
    #[test]
    fn without_wi_fi_or_ethernet_it_says_why() {
        let pc = [
            adapter("Wi-Fi", Kind::WiFi, false, &["192.168.1.20"]),
            adapter("Ethernet", Kind::Ethernet, true, &["203.0.113.4"]),
            adapter("Overlay", windows_kind(53, 0), true, &["fd7a:115c:a1e0::9"]),
            adapter("Teredo", windows_kind(131, 0), true, &["2001:db8::9"]),
        ];
        // The overlay network's adapter has only IPv6: not said, as only IPv4 counts.
        let e = choose(&pc, None).unwrap_err();
        assert_eq!(
            e,
            "No Wi-Fi or Ethernet adapter of this PC has a local IPv4 address for a phone to \
             reach (left out: Wi-Fi, not connected; Ethernet, no local IPv4 address). ApduStudio listens for phones on the Wi-Fi or the Ethernet \
             network only: connect this PC to the phone's network, then listen again."
        );
        assert!(choose(&[], None)
            .unwrap_err()
            .starts_with("No Wi-Fi or Ethernet"));
    }

    #[test]
    fn windows_types_and_tunnels() {
        assert_eq!(windows_kind(6, 0), Kind::Ethernet);
        assert_eq!(windows_kind(71, 0), Kind::WiFi);
        assert_eq!(windows_kind(6, 3), Kind::Tunnel, "a tunnel type: a tunnel");
        assert_eq!(windows_kind(131, 0), Kind::Tunnel);
        assert_eq!(windows_kind(23, 0), Kind::PointToPoint);
        assert_eq!(windows_kind(24, 0), Kind::Loopback);
        assert_eq!(windows_kind(53, 0), Kind::Virtual);
        assert_eq!(windows_kind(144, 0), Kind::Other(144));
    }

    #[test]
    fn unix_names_flags_and_types() {
        let k = |name, sys| unix_kind(name, false, false, sys, false);
        assert_eq!(k("enp3s0", Some(1)), Kind::Ethernet);
        assert_eq!(unix_kind("wlp2s0", false, false, Some(1), true), Kind::WiFi);
        assert_eq!(
            unix_kind("lo", true, false, Some(772), false),
            Kind::Loopback
        );
        for tunnel in ["tun0", "tap0", "wg0", "tailscale0", "zt5u4y", "utun3"] {
            assert_eq!(k(tunnel, Some(1)), Kind::Tunnel, "{tunnel}");
        }
        for virt in [
            "docker0",
            "veth12ab",
            "virbr0",
            "br-5f2c",
            "vmnet8",
            "vnic0",
            "vmenet0",
            "feth2",
            "bridge100",
            "awdl0",
        ] {
            assert_eq!(k(virt, Some(1)), Kind::Virtual, "{virt}");
        }
        assert_eq!(k("ppp0", Some(512)), Kind::PointToPoint);
        assert_eq!(
            unix_kind("eth1", false, true, Some(1), false),
            Kind::PointToPoint
        );
        assert_eq!(k("sit0", Some(776)), Kind::Tunnel);
        assert_eq!(k("ib0", Some(32)), Kind::Other(32));
        // macOS: no /sys, the en interfaces are the Ethernet and the Wi-Fi.
        assert_eq!(k("en0", None), Kind::Ethernet);
        assert_eq!(k("gif0", None), Kind::Other(0));
    }

    #[test]
    fn local_ipv4_addresses_only() {
        for yes in ["10.1.2.3", "172.16.0.1", "192.168.1.20", "169.254.1.1"] {
            assert!(private(ip(yes)), "{yes}");
        }
        for no in [
            "8.8.8.8",
            "127.0.0.1",
            "100.71.8.9",
            "fd12:3456::5",
            "fe80::1",
            "2001:db8::5",
            "::1",
            "::ffff:192.168.1.20",
        ] {
            assert!(!private(ip(no)), "{no}");
        }
    }

    /// Four addresses at most: the private ones first, the default route's adapter's first
    /// among them, then the link-local ones.
    #[test]
    fn four_addresses_at_most() {
        let pc = [
            adapter(
                "Ethernet",
                Kind::Ethernet,
                true,
                &["169.254.3.4", "10.0.0.5"],
            ),
            routed(
                adapter(
                    "Wi-Fi",
                    Kind::WiFi,
                    true,
                    &["192.168.1.20", "192.168.1.21", "192.168.1.22"],
                ),
                50,
            ),
        ];
        let kept = choose(&pc, None).unwrap();
        assert_eq!(
            shown(&kept),
            [
                "Wi-Fi 192.168.1.20",
                "Wi-Fi 192.168.1.21",
                "Wi-Fi 192.168.1.22",
                "Ethernet 10.0.0.5",
            ]
        );
        let kept = choose(&pc[..1], None).unwrap();
        assert_eq!(shown(&kept), ["Ethernet 10.0.0.5", "Ethernet 169.254.3.4"]);
    }

    /// This PC's own adapters are listed, and what is kept is private and of Wi-Fi or
    /// Ethernet (nothing is said of which: the PC running the tests decides).
    #[test]
    fn this_pc_s_adapters_are_listed() {
        let adapters = adapters().unwrap();
        if let Ok(kept) = choose(&adapters, None) {
            for l in kept {
                assert!(private(l.ip), "{l}");
                let a = adapters.iter().find(|a| a.name == l.interface).unwrap();
                assert!(
                    matches!(a.kind, Kind::Ethernet | Kind::WiFi) && a.up,
                    "{a:?}"
                );
                assert!(
                    a.kind == Kind::WiFi || a.hardware || a.default_route.is_some(),
                    "{a:?}"
                );
            }
        }
    }
}
