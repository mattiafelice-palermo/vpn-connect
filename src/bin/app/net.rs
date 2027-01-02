//! Whether Windows has a network, which one it is, and a message whenever that changes.
use crate::{post, Msg};
use windows::Win32::{Foundation::HANDLE, NetworkManagement::IpHelper::*, Networking::WinSock::*};

pub fn online() -> bool {
    let mut h = NL_NETWORK_CONNECTIVITY_HINT::default();
    unsafe { GetNetworkConnectivityHint(&mut h).is_err() || ![NetworkConnectivityLevelHintNone, NetworkConnectivityLevelHintLocalAccess].contains(&h.ConnectivityLevel) }
}

/// One way to the internet: the adapter, this PC's address there and the router.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Way { adapter: u64, address: u32, router: u32, cost: u32 }
impl Way { pub fn same(&self, o: &Way) -> bool { (self.adapter, self.address, self.router) == (o.adapter, o.address, o.router) } }

/// Kinds of adapter that VPNs use: dial-up (Windows' own VPNs), virtual and tunnel. This VPN is one of them.
fn virtual_(kind: u32) -> bool { matches!(kind, 23 | 53 | 131) }

/// The name of another VPN that is on, if it has one worth showing. `own` is this VPN's adapter.
pub fn other(own: u64) -> Option<String> {
    let mut out = None;
    unsafe {
        let mut t = std::ptr::null_mut();
        if GetIpForwardTable2(AF_INET, &mut t).is_err() { return None; }
        // A VPN for everything takes over the default route, in one piece or in two halves
        for r in std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize).iter().filter(|r| r.DestinationPrefix.PrefixLength <= 1 && r.InterfaceLuid.Value != own) {
            let mut i = MIB_IF_ROW2 { InterfaceLuid: r.InterfaceLuid, ..Default::default() };
            let mut p = MIB_IPINTERFACE_ROW { Family: AF_INET, InterfaceLuid: r.InterfaceLuid, ..Default::default() };
            if GetIfEntry2(&mut i).is_err() || !virtual_(i.Type) || GetIpInterfaceEntry(&mut p).is_err() || !p.Connected { continue; }
            let n = String::from_utf16_lossy(&i.Alias).trim_end_matches('\0').to_string();
            // Names Windows makes up say nothing
            if !n.is_empty() && !n.starts_with("Local Area Connection") && !n.starts_with("Ethernet") { out = Some(n); break; }
        }
        FreeMibTable(t as _);
    }
    out
}

/// Every way to the internet but those through a VPN, the preferred one first.
pub fn ways() -> Vec<Way> {
    #[cfg(feature = "demo")]
    if let Ok(t) = std::fs::read_to_string(crate::config::dir().join("net.txt")) {
        return t.split_whitespace().filter_map(|n| n.parse().ok()).map(|n| Way { adapter: 1, address: n, router: n, cost: 0 }).collect();
    }
    let mut out = vec![];
    unsafe {
        let (mut r, mut a) = (std::ptr::null_mut(), std::ptr::null_mut());
        if GetIpForwardTable2(AF_INET, &mut r).is_err() { return out; }
        if GetUnicastIpAddressTable(AF_INET, &mut a).is_err() { FreeMibTable(r as _); return out; }
        let own = std::slice::from_raw_parts((*a).Table.as_ptr(), (*a).NumEntries as usize);
        for r in std::slice::from_raw_parts((*r).Table.as_ptr(), (*r).NumEntries as usize).iter().filter(|r| r.DestinationPrefix.PrefixLength == 0) {
            let mut i = MIB_IF_ROW2 { InterfaceLuid: r.InterfaceLuid, ..Default::default() };
            if GetIfEntry2(&mut i).is_err() || virtual_(i.Type) { continue; }
            let mut p = MIB_IPINTERFACE_ROW { Family: AF_INET, InterfaceLuid: r.InterfaceLuid, ..Default::default() };
            if GetIpInterfaceEntry(&mut p).is_err() || !p.Connected { continue; }
            let Some(own) = own.iter().find(|a| a.InterfaceLuid.Value == r.InterfaceLuid.Value && a.DadState == IpDadStatePreferred) else { continue };
            out.push(Way { adapter: r.InterfaceLuid.Value, address: own.Address.Ipv4.sin_addr.S_un.S_addr, router: r.NextHop.Ipv4.sin_addr.S_un.S_addr, cost: r.Metric.saturating_add(p.Metric) });
        }
        FreeMibTable(a as _);
        FreeMibTable(r as _);
    }
    out.sort_by_key(|w| w.cost);
    out
}

unsafe extern "system" fn changed(_: *const core::ffi::c_void, _: NL_NETWORK_CONNECTIVITY_HINT) { post(Msg::Network); }
unsafe extern "system" fn moved(_: *const core::ffi::c_void, _: *const MIB_UNICASTIPADDRESS_ROW, _: MIB_NOTIFICATION_TYPE) { post(Msg::Network); }
/// Starts the messages, which last as long as the app.
pub fn watch() -> bool {
    let (mut h, mut a) = (HANDLE::default(), HANDLE::default());
    unsafe {
        let _ = NotifyNetworkConnectivityHintChange(Some(changed), None, false, &mut h);
        // From one Wi-Fi straight to another, the first message may not come
        let _ = NotifyUnicastIpAddressChange(AF_INET, Some(moved), None, false, &mut a);
    }
    online()
}

#[cfg(test)]
#[test]
fn a_way_stays_the_same_when_only_its_cost_changes() {
    let a = Way { adapter: 1, address: 2, router: 3, cost: 10 };
    assert!(a.same(&Way { cost: 50, ..a }) && !a.same(&Way { address: 9, ..a }) && !a.same(&Way { router: 9, ..a }) && !a.same(&Way { adapter: 9, ..a }));
    // Reading Windows' tables must work on any PC, with or without a network
    for w in ways() { assert!(w.adapter != 0 && w.address != 0); }
}
