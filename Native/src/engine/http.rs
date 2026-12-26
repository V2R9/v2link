//! Web requests through Windows' own WinHTTP: directly, or through one of the engine's local ports.
use super::sys::wide;
use crate::logic::parser::Res;
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::GetLastError;
use windows::Win32::Networking::WinHttp::*;

struct H(*mut c_void);
impl Drop for H { fn drop(&mut self) { if !self.0.is_null() { unsafe { let _ = WinHttpCloseHandle(self.0); } } } }
pub struct Resp { pub status: u32, pub head: String, pub body: Vec<u8> }
impl Resp { pub fn text(&self) -> String { String::from_utf8_lossy(&self.body).trim_start_matches('\u{feff}').to_string() } pub fn header(&self, n: &str) -> Option<String> { header(&self.head, n) } }
fn header(head: &str, n: &str) -> Option<String> { head.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case(n)).map(|(_, v)| v.trim().to_string()) }
#[derive(Default, Clone, Copy)]
pub struct Ask<'a> { pub proxy: i64, pub ms: u32, pub head: &'a str, pub method: &'a str, pub body: &'a [u8], pub agent: &'a str, /** doesn’t follow to another address */ pub stay: bool, /** only the head is wanted */ pub brief: bool }
fn said() -> String {
    let e = unsafe { GetLastError() }.0;
    match e { 12002 => "The server took too long to answer".into(), 12007 => "The address could not be found".into(), 12029 => "The server can’t be reached".into(), 12030 | 12152 => "The connection was closed".into(), 12175 | 12044 | 12045 | 12037 | 12038 => "The secure connection failed".into(), 12017 => "Stopped".into(), _ => format!("Error {e}") }
}
/// one request. on_head gets the status and headers and says whether to go on; on_data gets the body in pieces, and stops by saying false.
pub fn stream(url: &str, a: Ask, mut on_head: impl FnMut(u32, &str) -> bool, mut on_data: impl FnMut(&[u8]) -> bool) -> Res<()> {
    let (scheme, rest) = url.split_once("://").ok_or("Invalid URL")?; let secure = scheme.eq_ignore_ascii_case("https"); if !secure && !scheme.eq_ignore_ascii_case("http") { return Err("Invalid URL".into()); }
    let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len()); let (host, path) = rest.split_at(cut); let path = path.split('#').next().unwrap(); let path = if path.is_empty() { "/".to_string() } else if path.starts_with('?') { format!("/{path}") } else { path.to_string() }; let host = host.rsplit('@').next().unwrap();
    let (name, port) = match host.rsplit_once(':') { Some((h, p)) if !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) => (h, p.parse().map_err(|_| "Invalid URL")?), _ => (host, if secure { 443 } else { 80 }) }; let ms = if a.ms == 0 { 25_000 } else { a.ms } as i32;
    unsafe {
        let agent = wide(if a.agent.is_empty() { "V2Link-Desktop/1.0" } else { a.agent }); let via = wide(&format!("127.0.0.1:{}", a.proxy)); let null = PCWSTR::null();
        let s = H(WinHttpOpen(PCWSTR(agent.as_ptr()), if a.proxy > 0 { WINHTTP_ACCESS_TYPE_NAMED_PROXY } else { WINHTTP_ACCESS_TYPE_NO_PROXY }, if a.proxy > 0 { PCWSTR(via.as_ptr()) } else { null }, null, 0)); if s.0.is_null() { return Err(said()); }
        let _ = WinHttpSetTimeouts(s.0, ms.min(8000), ms, ms, ms); let tls = 0x0800u32 | 0x2000; let _ = WinHttpSetOption(Some(s.0), WINHTTP_OPTION_SECURE_PROTOCOLS, Some(&tls.to_le_bytes())); let zip = 3u32; let _ = WinHttpSetOption(Some(s.0), WINHTTP_OPTION_DECOMPRESSION, Some(&zip.to_le_bytes()));
        let hw = wide(name); let c = H(WinHttpConnect(s.0, PCWSTR(hw.as_ptr()), port, 0)); if c.0.is_null() { return Err(said()); } let (pw, mw) = (wide(&path), wide(if a.method.is_empty() { "GET" } else { a.method }));
        let r = H(WinHttpOpenRequest(c.0, PCWSTR(mw.as_ptr()), PCWSTR(pw.as_ptr()), null, null, std::ptr::null(), if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) })); if r.0.is_null() { return Err(said()); }
        if !a.head.is_empty() { let h: Vec<u16> = a.head.encode_utf16().collect(); let _ = WinHttpAddRequestHeaders(r.0, &h, WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE); }
        if a.stay { let f = WINHTTP_DISABLE_REDIRECTS; let _ = WinHttpSetOption(Some(r.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&f.to_le_bytes())); } let e = |_| said(); WinHttpSendRequest(r.0, None, if a.body.is_empty() { None } else { Some(a.body.as_ptr() as *const _) }, a.body.len() as u32, a.body.len() as u32, 0).map_err(e)?; WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(e)?;
        let (mut code, mut n) = (0u32, 4u32); let _ = WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, w!(""), Some(&mut code as *mut _ as *mut _), &mut n, std::ptr::null_mut());
        let mut n = 0u32; let _ = WinHttpQueryHeaders(r.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, w!(""), None, &mut n, std::ptr::null_mut()); let mut h = vec![0u16; n as usize / 2 + 1]; let _ = WinHttpQueryHeaders(r.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, w!(""), Some(h.as_mut_ptr() as *mut _), &mut n, std::ptr::null_mut());
        if !on_head(code, &super::sys::from_wide(&h)) { return Ok(()); } let mut b = vec![0u8; 32768];
        loop { let mut got = 0u32; WinHttpReadData(r.0, b.as_mut_ptr() as *mut _, b.len() as u32, &mut got).map_err(e)?; if got == 0 || !on_data(&b[..got as usize]) { return Ok(()); } }
    }
}
pub fn ask(url: &str, a: Ask) -> Res<Resp> { let (mut status, mut head, mut body) = (0, String::new(), vec![]); stream(url, a, |s, h| { status = s; head = h.to_string(); !a.brief }, |d| { body.extend_from_slice(d); body.len() < 64 << 20 })?; Ok(Resp { status, head, body }) }
/// the page behind an address; an error page is an error
pub fn get(url: &str, proxy: i64, ms: u32) -> Res<Resp> { let r = ask(url, Ask { proxy, ms, ..Default::default() })?; if r.status >= 400 { return Err(format!("The server answered with error {}", r.status)); } Ok(r) }
/// a big file, with news about how far it is (0 to 1, or -1)
pub fn download(url: &str, proxy: i64, mut news: impl FnMut(f64)) -> Res<Vec<u8>> {
    let (total, code) = (std::cell::Cell::new(0u64), std::cell::Cell::new(0)); let mut b: Vec<u8> = vec![]; let mut last = std::time::Instant::now();
    stream(url, Ask { proxy, ms: 60_000, ..Default::default() }, |s, h| { code.set(s); total.set(header(h, "content-length").and_then(|x| x.parse().ok()).unwrap_or(0)); s < 400 }, |d| { if b.is_empty() { b.reserve(total.get().min(100 << 20) as usize); } b.extend_from_slice(d); if last.elapsed().as_millis() > 200 { last = std::time::Instant::now(); news(if total.get() > 0 { b.len() as f64 / total.get() as f64 } else { -1.0 }); } true })?;
    if code.get() >= 400 { return Err(format!("The server answered with error {}", code.get())); } if (b.len() as u64) < total.get() { return Err("The download was cut off".into()); } news(1.0); Ok(b)
}
/// a small question to a program on this PC (the engine's counters): no library, no waiting
pub fn local(port: i64, path: &str) -> Option<String> {
    use std::io::{Read, Write}; let t = std::time::Duration::from_secs(2); let mut s = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port as u16)), t).ok()?; let _ = s.set_read_timeout(Some(t)); s.write_all(format!("GET {path} HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).ok()?; let mut b = vec![]; s.read_to_end(&mut b).ok()?; let i = b.windows(4).position(|w| w == b"\r\n\r\n")?; Some(String::from_utf8_lossy(&b[i + 4..]).into_owned())
}
