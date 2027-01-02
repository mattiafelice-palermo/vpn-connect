//! Tunnel figures straight from Windows, read only while the window is open.
use std::net::Ipv4Addr;
use windows::Win32::{NetworkManagement::{IpHelper::*, Ndis::NET_LUID_LH}, Networking::WinSock::*};

#[derive(Default, Clone)]
pub struct Sample { pub rx: u64, pub tx: u64, pub mtu: u32, pub dns: Option<Ipv4Addr>, pub routes: String, pub luid: Option<u64> }

fn ip(a: &SOCKADDR_INET) -> Option<Ipv4Addr> { unsafe { (a.si_family == AF_INET).then(|| Ipv4Addr::from(u32::from_be(a.Ipv4.sin_addr.S_un.S_addr))) } }

/// Counts traffic. The rest is taken over from `last` unless `full` asks for it.
pub fn sample(address: &str, last: &Sample, full: bool) -> Option<Sample> {
    let me: Ipv4Addr = address.parse().ok()?;
    unsafe {
        if let Some(l) = last.luid.filter(|_| !full) {
            let mut row = MIB_IF_ROW2 { InterfaceLuid: NET_LUID_LH { Value: l }, ..Default::default() };
            if GetIfEntry2(&mut row).is_ok() { return Some(Sample { rx: row.InOctets, tx: row.OutOctets, ..last.clone() }); }
        }
        let mut t = std::ptr::null_mut();
        GetUnicastIpAddressTable(AF_INET, &mut t).ok().ok()?;
        let luid = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize).iter().find(|r| ip(&r.Address) == Some(me)).map(|r| r.InterfaceLuid);
        FreeMibTable(t as _);
        let luid = luid?;
        let mut row = MIB_IF_ROW2 { InterfaceLuid: luid, ..Default::default() };
        GetIfEntry2(&mut row).ok().ok()?;
        Some(Sample { rx: row.InOctets, tx: row.OutOctets, mtu: ip_mtu(luid).unwrap_or(row.Mtu), dns: dns(luid), routes: routes(luid, me), luid: Some(luid.Value) })
    }
}

unsafe fn ip_mtu(l: NET_LUID_LH) -> Option<u32> {
    let mut r = MIB_IPINTERFACE_ROW { Family: AF_INET, InterfaceLuid: l, ..Default::default() };
    GetIpInterfaceEntry(&mut r).ok().ok()?;
    Some(r.NlMtu)
}

unsafe fn dns(l: NET_LUID_LH) -> Option<Ipv4Addr> {
    let mut n = 32768u32;
    let mut b = vec![0u64; n as usize / 8];
    let p = b.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
    if GetAdaptersAddresses(AF_INET.0 as u32, GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_UNICAST, None, Some(p), &mut n) != 0 { return None; }
    let mut a = p;
    while !a.is_null() {
        if (*a).Luid.Value == l.Value {
            let d = (*a).FirstDnsServerAddress;
            return if d.is_null() { None } else { ip(&*((*d).Address.lpSockaddr as *const SOCKADDR_INET)) };
        }
        a = (*a).Next;
    }
    None
}

unsafe fn routes(l: NET_LUID_LH, me: Ipv4Addr) -> String {
    let mut t = std::ptr::null_mut();
    if GetIpForwardTable2(AF_INET, &mut t).is_err() { return "Unknown".into(); }
    let (mut n, mut all) = (0, false);
    for r in std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize).iter().filter(|r| r.InterfaceLuid.Value == l.Value) {
        let (Some(p), len) = (ip(&r.DestinationPrefix.Prefix), r.DestinationPrefix.PrefixLength) else { continue };
        if len <= 1 { all = true; }
        if !p.is_multicast() && p != Ipv4Addr::BROADCAST && p != me { n += 1; }
    }
    FreeMibTable(t as _);
    if all { "All traffic".into() } else if n == 1 { "1 network".into() } else { format!("{n} networks") }
}

pub fn ping(to: Ipv4Addr) -> Option<u32> { echo(to).ok() }

/// The time a ping took, or why there was no answer.
fn echo(to: Ipv4Addr) -> Result<u32, u32> {
    unsafe {
        let h = IcmpCreateFile().map_err(|_| 0u32)?;
        let mut out = [0u64; 32];
        let n = IcmpSendEcho(h, u32::from_ne_bytes(to.octets()), b"vpnconnect".as_ptr() as _, 10, None, out.as_mut_ptr() as _, 256, 1500);
        let e = windows::Win32::Foundation::GetLastError().0;
        let _ = IcmpCloseHandle(h);
        let r = &*(out.as_ptr() as *const ICMP_ECHO_REPLY);
        if n == 0 { Err(e) } else if r.Status == 0 { Ok(r.RoundTripTime) } else { Err(r.Status) }
    }
}

/// Whether Windows itself refuses to send into the VPN, as it does when another VPN's kill switch or a firewall tells it to,
/// and what to do about it. A server that does not answer is something else and gives another result.
pub fn blocked(address: &str) -> Option<String> {
    #[cfg(feature = "demo")]
    if std::env::var_os("VPN_CONNECT_DATA").is_some() { return std::fs::read_to_string(crate::config::dir().join("blocked.txt")).ok().map(|n| advice(Some(n.trim()).filter(|n| !n.is_empty()))); }
    let s = sample(address, &Sample::default(), true)?;
    let to = s.dns?;
    // IP_GENERAL_FAILURE, twice, because it also happens for a moment while an adapter is being set up
    for i in 0..2 {
        if i > 0 { std::thread::sleep(std::time::Duration::from_millis(1500)); }
        if echo(to) != Err(11050) { return None; }
    }
    Some(advice(crate::net::other(s.luid?).as_deref()))
}
pub fn advice(other: Option<&str>) -> String {
    match other {
        Some(n) => format!("Windows refuses to send anything through this VPN. {n} is on too, and its kill switch is the likely cause. Disconnect {n} or turn that off."),
        None => "Windows refuses to send anything through this VPN. The usual cause is the kill switch of another VPN, or a firewall.".into(),
    }
}
