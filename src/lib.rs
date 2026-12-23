//! Code shared by the app, the background service and the installer.
pub mod pipe;
pub mod proto;
pub mod saml;

pub const SERVICE_NAME: &str = "VpnConnectService";
pub const PIPE_NAME: &str = r"\\.\pipe\vpn-connect";
pub const ADAPTER: &str = "VPN Connect";

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
