//! Small WinHTTP client: Windows' own TLS and proxy settings, no extra library in memory.
use base64::Engine;
use std::ffi::c_void;
use vpn_core::wide;
use windows::{core::*, Win32::{Networking::WinHttp::*, Security::Cryptography::*}};

pub enum NetErr { Certificate, Other(String) }
impl NetErr {
    pub fn text(&self) -> String {
        match self {
            NetErr::Certificate => "The server's certificate is not trusted.".into(),
            NetErr::Other(s) => s.clone(),
        }
    }
}
struct H(*mut c_void);
impl Drop for H { fn drop(&mut self) { unsafe { let _ = WinHttpCloseHandle(self.0); } } }
fn h(p: *mut c_void) -> std::result::Result<H, NetErr> { if p.is_null() { Err(err(Error::from_win32())) } else { Ok(H(p)) } }
fn err(e: Error) -> NetErr {
    NetErr::Other(match e.code().0 as u32 & 0xffff {
        12175 => return NetErr::Certificate,
        12007 => "The server name could not be found. Check the address and your internet connection.".into(),
        12029 | 12030 => "The server could not be reached.".into(),
        12002 => "The server took too long to answer.".into(),
        c => format!("Network error {c}."),
    })
}

pub fn pin_of(cert: *const CERT_CONTEXT) -> Option<String> {
    unsafe {
        let mut out = [0u8; 32];
        let mut n = 32u32;
        CryptHashPublicKeyInfo(None, CALG_SHA_256, 0, X509_ASN_ENCODING, &(*(*cert).pCertInfo).SubjectPublicKeyInfo, Some(out.as_mut_ptr()), &mut n).ok()?;
        Some(format!("pin-sha256:{}", base64::engine::general_purpose::STANDARD.encode(out)))
    }
}

/// HTTPS only. With a pin, the server must present exactly that key, checked before any form data is sent.
pub fn request(url: &str, form: Option<&str>, agent: &str, pin: Option<&str>, max: usize) -> std::result::Result<(u32, Vec<u8>), NetErr> {
    request_with(url, form, agent, pin, max, |_, _| {})
}
/// Also tells how many bytes have come, of how many (0 when the server does not say).
pub fn request_with(url: &str, form: Option<&str>, agent: &str, pin: Option<&str>, max: usize, seen: impl Fn(usize, usize)) -> std::result::Result<(u32, Vec<u8>), NetErr> {
    let rest = url.strip_prefix("https://").ok_or(NetErr::Other("Only secure addresses are supported.".into()))?;
    let (auth, path) = rest.find(['/', '?']).map_or((rest, "/".to_string()), |i| (&rest[..i], if rest[i..].starts_with('?') { format!("/{}", &rest[i..]) } else { rest[i..].into() }));
    let (host, port) = auth.split_once(':').map_or((auth, 443), |(a, p)| (a, p.parse().unwrap_or(443)));
    unsafe {
        let s = h(WinHttpOpen(PCWSTR(wide(agent).as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        let _ = WinHttpSetTimeouts(s.0, 8000, 8000, 12000, 15000);
        let c = h(WinHttpConnect(s.0, PCWSTR(wide(host).as_ptr()), port, 0))?;
        let verb = if form.is_some() { w!("POST") } else { w!("GET") };
        let r = h(WinHttpOpenRequest(c.0, verb, PCWSTR(wide(&path).as_ptr()), None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        let set = |o: u32, v: u32| WinHttpSetOption(Some(r.0), o, Some(&v.to_ne_bytes()));
        let _ = set(WINHTTP_OPTION_DECOMPRESSION, 3);
        if pin.is_some() {
            set(WINHTTP_OPTION_SECURITY_FLAGS, 0x100 | 0x200 | 0x1000 | 0x2000).map_err(err)?;
            set(WINHTTP_OPTION_REDIRECT_POLICY, 0).map_err(err)?;
        }
        let head: Vec<u16> = form.map_or(vec![], |_| "Content-Type: application/x-www-form-urlencoded".encode_utf16().collect());
        let body = form.unwrap_or("").as_bytes();
        WinHttpSendRequest(r.0, (!head.is_empty()).then_some(&head[..]), None, 0, body.len() as u32, 0).map_err(err)?;
        if let Some(want) = pin {
            let mut cert: *const CERT_CONTEXT = std::ptr::null();
            let mut n = size_of::<usize>() as u32;
            WinHttpQueryOption(r.0, WINHTTP_OPTION_SERVER_CERT_CONTEXT, Some(&mut cert as *mut _ as _), &mut n).map_err(err)?;
            let got = pin_of(cert);
            let _ = CertFreeCertificateContext(Some(cert));
            if got.as_deref() != Some(want) { return Err(NetErr::Certificate); }
        }
        if !body.is_empty() { let mut n = 0; WinHttpWriteData(r.0, Some(body.as_ptr() as _), body.len() as u32, &mut n).map_err(err)?; }
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(err)?;
        let (mut status, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut status as *mut _ as _), &mut n, std::ptr::null_mut()).map_err(err)?;
        let (mut size, mut n) = (0u32, 4u32);
        let _ = WinHttpQueryHeaders(r.0, WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut size as *mut _ as _), &mut n, std::ptr::null_mut());
        let (mut out, mut buf) = (vec![], [0u8; 8192]);
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut n).map_err(err)?;
            if n == 0 { break; }
            out.extend_from_slice(&buf[..n as usize]);
            seen(out.len(), size as usize);
            if out.len() > max { return Err(NetErr::Other("The server sent too much data.".into())); }
        }
        Ok((status, out))
    }
}
