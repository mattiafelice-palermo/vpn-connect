//! Messages between the app (normal user) and the service (LocalSystem): one JSON object per line.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum Request {
    Connect { host: String, user: String, secret: String, kind: Secret, pin: Option<String> },
    Disconnect,
    /// The network under the connection is gone: end it without waiting long for a goodbye.
    Drop,
}

/// Which one-time value openconnect receives on stdin.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Secret {
    PreloginCookie,
    PortalUserauthcookie,
}
impl Secret {
    pub fn usergroup(self) -> &'static str {
        match self {
            Secret::PreloginCookie => "gateway:prelogin-cookie",
            Secret::PortalUserauthcookie => "gateway:portal-userauthcookie",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    #[default]
    Idle,
    Connecting,
    Connected,
    Disconnecting,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Failure {
    Refused,
    Certificate(String),
    Dropped(String),
    Other(String),
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub phase: Phase,
    /// 0 contacting the gateway, 1 starting the tunnel, 2 setting routes and DNS
    pub step: u8,
    pub host: String,
    pub user: String,
    pub address: String,
    /// Unix seconds
    pub since: u64,
    pub transport: String,
    pub cipher: String,
    pub hip_requested: bool,
    /// Connected, but openconnect is trying to reach the gateway again
    pub retrying: bool,
    pub failure: Option<Failure>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum Event {
    Status(Status),
    Log { line: String },
}

/// The service runs as LocalSystem, so nothing from the pipe reaches a command line unchecked.
pub fn validate(req: &Request) -> Result<(), &'static str> {
    if let Request::Connect { host, user, secret, pin, .. } = req {
        if !valid_host(host) {
            return Err("Invalid server address");
        }
        if user.is_empty() || user.len() > 256 || user.chars().any(|c| c.is_control() || c == '"') {
            return Err("Invalid user name");
        }
        if secret.is_empty() || secret.len() > 8192 || secret.chars().any(|c| c.is_control()) {
            return Err("Invalid sign-in cookie");
        }
        if let Some(p) = pin {
            if !valid_pin(p) {
                return Err("Invalid certificate pin");
            }
        }
    }
    Ok(())
}

/// host or host:port, DNS names and IPv4 only.
pub fn valid_host(h: &str) -> bool {
    let (name, port) = h.split_once(':').map_or((h, None), |(n, p)| (n, Some(p)));
    let port_ok = port.is_none_or(|p| p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0));
    port_ok
        && !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|l| {
            !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

pub fn valid_pin(p: &str) -> bool {
    p.strip_prefix("pin-sha256:").is_some_and(|b| {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.decode(b).is_ok_and(|v| v.len() == 32)
    })
}

/// Removes anything that could be used to sign in. Unknown long tokens go too.
pub fn redact(line: &str, secrets: &[&str]) -> String {
    let mut s = line.to_string();
    for x in secrets.iter().filter(|x| x.len() >= 4) {
        s = s.replace(x, "[redacted]");
    }
    let low = s.to_ascii_lowercase();
    if ["key 0x", "authcookie", "prelogin-cookie=", "globalprotectcallback:", "samlrequest=", "samlresponse"].iter().any(|k| low.contains(k)) {
        return "[line with sign-in data removed]".into();
    }
    s.split(' ')
        .map(|w| {
            let token = w.len() >= 40 && !w.starts_with("pin-sha256:") && !w.contains("://") && !w.contains('\\') && w.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=_-%".contains(&b));
            if token { "[redacted]" } else { w }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn req(host: &str, user: &str, secret: &str, pin: Option<&str>) -> Request {
        Request::Connect { host: host.into(), user: user.into(), secret: secret.into(), kind: Secret::PreloginCookie, pin: pin.map(Into::into) }
    }
    #[test]
    fn hosts() {
        for ok in ["vpn.example.com", "a-b.c:4443", "10.0.0.1"] { assert!(valid_host(ok), "{ok}"); }
        for bad in ["", "-x.com", "--script=evil", "a b", "a/b", "a.com:0", "a.com:x", "a..b", "https://a.com", "a.com --x", "a.com:+5"] { assert!(!valid_host(bad), "{bad}"); }
    }
    #[test]
    fn injection_is_rejected() {
        assert!(validate(&req("vpn.example.com", "me@example.com", "abc", None)).is_ok());
        assert!(validate(&req("vpn.example.com", "me\n--script=x", "abc", None)).is_err());
        assert!(validate(&req("vpn.example.com", "me\" --script=x", "abc", None)).is_err());
        assert!(validate(&req("vpn.example.com", "me", "abc\nsecond", None)).is_err());
        assert!(validate(&req("vpn.example.com", "me", "abc", Some("pin-sha256:nope"))).is_err());
        assert!(validate(&req("vpn.example.com", "me", "abc", Some("pin-sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="))).is_ok());
    }
    #[test]
    fn secrets_never_survive() {
        assert_eq!(redact("cookie is s3cretvalue ok", &["s3cretvalue"]), "cookie is [redacted] ok");
        assert!(!redact("ESP encryption type AES key 0xdeadbeef", &[]).contains("deadbeef"));
        assert!(!redact(&format!("x {} y", "A1".repeat(30)), &[]).contains("A1A1"));
        assert!(redact("Connected to 10.0.0.1:443", &[]).contains("10.0.0.1:443"));
    }
}
