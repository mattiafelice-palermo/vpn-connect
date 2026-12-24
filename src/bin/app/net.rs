//! Whether Windows has a network, and a message whenever that changes.
use crate::{post, Msg};
use windows::Win32::{Foundation::HANDLE, NetworkManagement::IpHelper::*, Networking::WinSock::*};

pub fn online() -> bool {
    let mut h = NL_NETWORK_CONNECTIVITY_HINT::default();
    unsafe { GetNetworkConnectivityHint(&mut h).is_err() || ![NetworkConnectivityLevelHintNone, NetworkConnectivityLevelHintLocalAccess].contains(&h.ConnectivityLevel) }
}
unsafe extern "system" fn changed(_: *const core::ffi::c_void, _: NL_NETWORK_CONNECTIVITY_HINT) { post(Msg::Network); }
/// Starts the messages, which last as long as the app.
pub fn watch() -> bool {
    let mut h = HANDLE::default();
    unsafe { let _ = NotifyNetworkConnectivityHintChange(Some(changed), None, false, &mut h); }
    online()
}
