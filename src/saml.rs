//! GlobalProtect prelogin, portal config and SAML callback parsing. No I/O here, so it can all be tested.
use base64::{engine::general_purpose::{STANDARD, URL_SAFE}, Engine};

#[derive(Debug, Clone, PartialEq)]
pub enum Start {
    Url(String),
    Html(String),
}

#[derive(Debug, PartialEq)]
pub struct Auth {
    pub user: String,
    pub cookie: String,
    /// true when the value is a portal-userauthcookie
    pub portal_cookie: bool,
}

pub fn tag(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let i = xml.find(&open)? + open.len();
    let j = xml[i..].find(&format!("</{name}>"))? + i;
    Some(unescape(xml[i..j].trim()))
}

pub fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&")
}

pub fn b64(s: &str) -> Option<Vec<u8>> {
    let mut c: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    while c.len() % 4 != 0 {
        c.push('=');
    }
    STANDARD.decode(&c).or_else(|_| URL_SAFE.decode(&c)).ok()
}

pub fn parse_prelogin(xml: &str) -> Result<(Start, String), String> {
    if !xml.contains("<prelogin-response") {
        return Err("The server did not answer like a GlobalProtect gateway.".into());
    }
    if !tag(xml, "status").is_some_and(|s| s.eq_ignore_ascii_case("success")) {
        let m = tag(xml, "msg").filter(|m| !m.is_empty()).unwrap_or("The server refused to start a sign-in.".into());
        return Err(m);
    }
    let method = tag(xml, "saml-auth-method").unwrap_or_default().to_ascii_uppercase();
    let raw = tag(xml, "saml-request").and_then(|r| b64(&r)).and_then(|b| String::from_utf8(b).ok());
    match (method.as_str(), raw) {
        ("REDIRECT", Some(u)) if u.starts_with("https://") => Ok((Start::Url(u), method)),
        ("POST", Some(h)) => Ok((Start::Html(h), method)),
        ("", _) => Err("This server does not use single sign-on, which is the only sign-in this app supports.".into()),
        _ => Err("The server sent a sign-in request this app could not read.".into()),
    }
}

/// Accepts a whole `globalprotectcallback:` link, or an HTML page or header block holding the same tags.
pub fn parse_callback(s: &str) -> Result<Auth, String> {
    let s = s.trim().trim_matches('"');
    let bad = || "That is not a complete sign-in link.".to_string();
    let body = match s.strip_prefix("globalprotectcallback:") {
        Some(p) => {
            let p = percent(p);
            if p.starts_with("cas-as=") {
                return Err("This server uses Palo Alto's Cloud Authentication Service, which is not supported yet.".into());
            }
            String::from_utf8(b64(&p).ok_or_else(bad)?).map_err(|_| bad())?
        }
        None => s.to_string(),
    };
    if tag(&body, "saml-auth-status").as_deref() != Some("1") {
        return Err("Your organisation's sign-in did not complete.".into());
    }
    let user = tag(&body, "saml-username").filter(|u| !u.is_empty()).ok_or_else(bad)?;
    let pick = |n| tag(&body, n).filter(|v| !v.is_empty() && v != "empty");
    if let Some(cookie) = pick("prelogin-cookie") {
        return Ok(Auth { user, cookie, portal_cookie: false });
    }
    pick("portal-userauthcookie").map(|cookie| Auth { user, cookie, portal_cookie: true }).ok_or_else(bad)
}

fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let (mut o, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(v) => { o.push(v); i += 3 }
            None => { o.push(b[i]); i += 1 }
        }
    }
    String::from_utf8_lossy(&o).into_owned()
}

pub fn form(pairs: &[(&str, &str)]) -> String {
    let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    pairs.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}

#[derive(Debug, PartialEq)]
pub struct Portal {
    pub gateways: Vec<String>,
    pub userauthcookie: Option<String>,
}

pub fn parse_portal(xml: &str) -> Result<Portal, String> {
    let fail = || "The portal accepted the sign-in but sent no gateway list.".to_string();
    let sect = xml.find("<gateways>").and_then(|i| xml[i..].find("</gateways>").map(|j| &xml[i..i + j])).ok_or_else(fail)?;
    let ext = sect.find("<external>").map_or(sect, |i| &sect[i..]);
    let mut gateways = vec![];
    let mut rest = ext;
    while let Some(i) = rest.find("<entry name=\"") {
        rest = &rest[i + 13..];
        if let Some(j) = rest.find('"') {
            let h = unescape(&rest[..j]);
            // Nested entries (priority rules, regions) are not host names
            if crate::proto::valid_host(&h) && h.contains('.') && !gateways.contains(&h) {
                gateways.push(h);
            }
        }
    }
    if gateways.is_empty() {
        return Err(fail());
    }
    let userauthcookie = tag(xml, "portal-userauthcookie").filter(|c| !c.is_empty() && c != "empty");
    Ok(Portal { gateways, userauthcookie })
}

/// Logo address from Microsoft's sign-in page, which carries the organisation's branding before anyone signs in.
pub fn parse_branding(html: &str) -> Option<String> {
    let i = html.find("$Config=")? + 8;
    let cfg: serde_json::Value = serde_json::Deserializer::from_str(&html[i..]).into_iter().next()?.ok()?;
    let b = cfg.get("staticTenantBranding")?.as_array()?.first()?;
    ["BannerLogo", "TileLogo"].iter().filter_map(|k| b.get(k)?.as_str()).find(|u| logo_url_ok(u)).map(Into::into)
}

/// Only Microsoft's own image hosts, only over HTTPS.
pub fn logo_url_ok(u: &str) -> bool {
    let host = u.strip_prefix("https://").and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("");
    [".msauthimages.net", ".msftauthimages.net", ".msauth.net", ".msftauth.net"].iter().any(|s| host.ends_with(s)) && !host.contains(['@', ':'])
}

#[cfg(test)]
mod tests {
    use super::*;
    const CB: &str = "<html><!-- <saml-auth-status>1</saml-auth-status><prelogin-cookie>abc+/=</prelogin-cookie><saml-username>me@example.com</saml-username><saml-slo>no</saml-slo><saml-SessionNotOnOrAfter></saml-SessionNotOnOrAfter> --></html>";
    fn pre(m: &str, r: &str) -> String {
        format!("<?xml version=\"1.0\"?><prelogin-response><status>Success</status><saml-auth-method>{m}</saml-auth-method><saml-request>{}</saml-request></prelogin-response>", STANDARD.encode(r))
    }
    #[test]
    fn callback_formats() {
        let want = Auth { user: "me@example.com".into(), cookie: "abc+/=".into(), portal_cookie: false };
        let link = format!("globalprotectcallback:{}", STANDARD.encode(CB));
        assert_eq!(parse_callback(&link).unwrap(), want);
        assert_eq!(parse_callback(&format!(" \"{}\" ", link.trim_end_matches('='))).unwrap(), want);
        assert_eq!(parse_callback(&link.replace('=', "%3D")).unwrap(), want);
        assert_eq!(parse_callback(CB).unwrap(), want);
    }
    #[test]
    fn callback_failures() {
        assert!(parse_callback(&CB.replace(">1<", ">0<")).is_err());
        assert!(parse_callback("globalprotectcallback:@@@").is_err());
        assert!(parse_callback("globalprotectcallback:cas-as=1&un=x").is_err());
        assert!(parse_callback(&CB.replace("abc+/=", "")).is_err());
    }
    #[test]
    fn prelogin() {
        assert_eq!(parse_prelogin(&pre("REDIRECT", "https://login.example.com/saml2?x=1&y=2")).unwrap().0, Start::Url("https://login.example.com/saml2?x=1&y=2".into()));
        assert_eq!(parse_prelogin(&pre("POST", "<form></form>")).unwrap().0, Start::Html("<form></form>".into()));
        assert!(parse_prelogin(&pre("REDIRECT", "http://plain.example.com")).is_err());
        assert!(parse_prelogin("<html>404</html>").is_err());
        assert!(parse_prelogin("<prelogin-response><status>Error</status><msg>GlobalProtect portal does not exist</msg></prelogin-response>").unwrap_err().contains("does not exist"));
    }
    #[test]
    fn portal() {
        let x = "<policy><portal-userauthcookie>empty</portal-userauthcookie><gateways><cutoff-time>5</cutoff-time><external><list><entry name=\"vpn.example.com\"><priority-rule><entry name=\"Any\"><priority>1</priority></entry></priority-rule><description>Portal VPN</description></entry></list></external></gateways></policy>";
        assert_eq!(parse_portal(x).unwrap(), Portal { gateways: vec!["vpn.example.com".into()], userauthcookie: None });
        assert_eq!(parse_portal(&x.replace(">empty<", ">tok<")).unwrap().userauthcookie.as_deref(), Some("tok"));
        assert!(parse_portal("<policy/>").is_err());
    }
    #[test]
    fn branding() {
        let page = |u: &str| format!("<script>//<![CDATA[\n$Config={{\"a\":1,\"staticTenantBranding\":[{{\"Locale\":0,\"BannerLogo\":\"{u}\"}}]}};\n//]]></script>");
        assert!(parse_branding(&page("https://aadcdn.msauthimages.net/x/bannerlogo?ts=1")).is_some());
        assert!(parse_branding(&page("https://evil.example.com/x")).is_none());
        assert!(parse_branding(&page("http://aadcdn.msauthimages.net/x")).is_none());
        assert!(!logo_url_ok("https://evil.com/.msauthimages.net"));
        assert!(!logo_url_ok("https://evil.com@x.msauthimages.net"));
        assert!(parse_branding("<html></html>").is_none());
    }
    #[test]
    fn form_encoding() {
        assert_eq!(form(&[("a", "x y&z"), ("b", "ü")]), "a=x%20y%26z&b=%C3%BC");
    }
}
