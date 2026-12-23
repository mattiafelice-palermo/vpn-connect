//! The steps that need the network but no window. Each runs on a short-lived thread and posts its result.
use crate::{config::{self, Path}, http, post, Msg};
use vpn_core::{proto::Secret, saml::{self, Start}};

const AGENT: &str = "PAN GlobalProtect";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stage { Gateway, Portal }

pub struct Ready { pub stage: Stage, pub host: String, pub start: Start }
pub enum Fail { Certificate, Text(String) }
impl From<http::NetErr> for Fail { fn from(e: http::NetErr) -> Fail { match e { http::NetErr::Certificate => Fail::Certificate, e => Fail::Text(e.text()) } } }

fn os() -> &'static str { "Microsoft Windows 11 Pro , 64-bit" }

fn prelogin(stage: Stage, host: &str, pin: Option<&str>) -> Result<Ready, Fail> {
    let dir = if stage == Stage::Gateway { "ssl-vpn" } else { "global-protect" };
    let form = saml::form(&[("tmp", "tmp"), ("clientVer", "4100"), ("clientos", "Windows"), ("os-version", os()), ("ipv6-support", "yes"), ("default-browser", "1"), ("cas-support", "yes")]);
    let (status, body) = http::request(&format!("https://{host}/{dir}/prelogin.esp"), Some(&form), AGENT, pin, 1 << 20)?;
    let parsed = saml::parse_prelogin(&String::from_utf8_lossy(&body));
    let how = parsed.as_ref().map_or("no single sign-on".into(), |(_, m)| format!("SAML {m}"));
    post(Msg::Log(format!("POST /{dir}/prelogin.esp: {status}, {how}")));
    let (start, _) = parsed.map_err(Fail::Text)?;
    Ok(Ready { stage, host: host.into(), start })
}

pub fn begin(gen: u32, host: String, path: Path, pin: Option<String>) {
    std::thread::spawn(move || {
        let p = pin.as_deref();
        let r = match path {
            Path::Gateway => prelogin(Stage::Gateway, &host, p),
            Path::Portal => prelogin(Stage::Portal, &host, p),
            // The portal is only worth asking when the address answers but is not a gateway.
            Path::Auto => prelogin(Stage::Gateway, &host, p).or_else(|e| prelogin(Stage::Portal, &host, p).map_err(|_| e)),
        };
        if let Ok(Ready { start: Start::Url(u), .. }) = &r { logo(&host, u); }
        post(Msg::Ready(gen, r));
    });
}

/// After a portal sign-in: fetch the gateway list. Without a portal cookie the gateway needs its own sign-in,
/// because the portal's prelogin-cookie is already used up.
pub fn portal(gen: u32, host: String, auth: saml::Auth, pin: Option<String>) {
    std::thread::spawn(move || {
        let go = || -> Result<(), Fail> {
            let name = std::env::var("COMPUTERNAME").unwrap_or("windows".into());
            let secret = if auth.portal_cookie { "portal-userauthcookie" } else { "prelogin-cookie" };
            let form = saml::form(&[("jnlpReady", "jnlpReady"), ("ok", "Login"), ("direct", "yes"), ("clientVer", "4100"), ("prot", "https:"), ("internal", "no"), ("ipv6-support", "yes"), ("clientos", "Windows"), ("os-version", os()), ("server", &host), ("computer", &name), ("user", &auth.user), ("passwd", ""), (secret, &auth.cookie)]);
            let (status, body) = http::request(&format!("https://{host}/global-protect/getconfig.esp"), Some(&form), AGENT, pin.as_deref(), 8 << 20)?;
            let cfg = saml::parse_portal(&String::from_utf8_lossy(&body)).map_err(Fail::Text)?;
            post(Msg::Log(format!("POST /global-protect/getconfig.esp: {status}, {} gateway(s)", cfg.gateways.len())));
            let gw = cfg.gateways[0].clone();
            match cfg.userauthcookie {
                Some(secret) => post(Msg::Tunnel(gen, gw, auth.user.clone(), secret, Secret::PortalUserauthcookie)),
                None => {
                    post(Msg::Log("Portal sent no sign-on cookie, the gateway needs its own sign-in".into()));
                    post(Msg::Ready(gen, prelogin(Stage::Gateway, &gw, if gw == host { pin.as_deref() } else { None })));
                }
            }
            Ok(())
        };
        if let Err(e) = go() { post(Msg::Ready(gen, Err(e))); }
    });
}

/// The organisation's logo, as shown on its Microsoft sign-in page. Refreshed weekly; never blocks a sign-in.
fn logo(host: &str, idp: &str) {
    if !idp.starts_with("https://login.microsoftonline.com/") { return; }
    let file = config::logo_file(host);
    if std::fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 7 * 86400)) { return; }
    let idp = idp.to_string();
    std::thread::spawn(move || {
        let agent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36 Edg/140.0";
        let img = http::request(&idp, None, agent, None, 4 << 20).ok()
            .and_then(|(_, page)| saml::parse_branding(&String::from_utf8_lossy(&page)))
            .and_then(|u| http::request(&u, None, agent, None, 4 << 20).ok())
            .filter(|(s, b)| *s == 200 && (b.starts_with(b"\x89PNG") || b.starts_with(b"\xff\xd8")));
        if let Some((_, b)) = img {
            let _ = std::fs::create_dir_all(file.parent().unwrap());
            if std::fs::write(&file, b).is_ok() { post(Msg::Logo); }
        }
    });
}
