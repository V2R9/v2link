//! Base64, link encoding, and how numbers are written.
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// normal or URL-safe, with or without the "=" at the end
pub fn b64bytes(s: &str) -> Option<Vec<u8>> {
    let c: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect(); let end = c.iter().rposition(|b| *b != b'=').map_or(0, |i| i + 1); if c.len() - end > 2 || end % 4 == 1 { return None; }
    let (mut out, mut acc, mut n) = (Vec::with_capacity(end * 3 / 4), 0u32, 0);
    for b in &c[..end] {
        let v = match b { b'A'..=b'Z' => b - b'A', b'a'..=b'z' => b - b'a' + 26, b'0'..=b'9' => b - b'0' + 52, b'+' | b'-' => 62, b'/' | b'_' => 63, _ => return None };
        acc = acc << 6 | v as u32; n += 6; if n >= 8 { n -= 8; out.push((acc >> n) as u8); }
    }
    Some(out)
}
pub fn b64decode(s: &str) -> Option<String> { b64bytes(s).map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string()) }
pub fn b64encode(b: &[u8]) -> String {
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) { let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32; for i in 0..4 { o.push(if i <= c.len() { B64[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' }); } }
    o
}
fn percent(s: &str, plus: bool, strict: bool) -> Option<String> {
    let b = s.as_bytes(); let (mut o, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        if b[i] == b'%' { if let Some(h) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) { o.push(h); i += 3; continue; } if strict { return None; } }
        o.push(if plus && b[i] == b'+' { b' ' } else { b[i] }); i += 1;
    }
    if strict { String::from_utf8(o).ok() } else { Some(String::from_utf8_lossy(&o).into_owned()) }
}
/// what a link says, or the text as it is when it isn’t encoded properly
pub fn decode_or(s: &str) -> String { percent(s, false, true).unwrap_or_else(|| s.to_string()) }
pub fn encode(s: &str) -> String { enc(s, "-_.!~*'()", false) }
fn enc(s: &str, keep: &str, plus: bool) -> String {
    let mut o = String::with_capacity(s.len()); for b in s.bytes() { if b.is_ascii_alphanumeric() || keep.as_bytes().contains(&b) { o.push(b as char); } else if plus && b == b' ' { o.push('+'); } else { o.push_str(&format!("%{b:02X}")); } } o
}
pub fn form_decode(q: &str) -> Vec<(String, String)> { q.split('&').filter(|p| !p.is_empty()).map(|p| { let (k, v) = p.split_once('=').unwrap_or((p, "")); (percent(k, true, false).unwrap(), percent(v, true, false).unwrap()) }).collect() }
pub fn form(q: &[(&str, String)]) -> String { q.iter().map(|(k, v)| format!("{}={}", enc(k, "*-._", true), enc(v, "*-._", true))).collect::<Vec<_>>().join("&") }

pub fn bytes(n: f64) -> String {
    if n < 1024.0 { return format!("{:.0} B", n.max(0.0)); } let u = ["KB", "MB", "GB", "TB"]; let (mut n, mut i) = (n / 1024.0, 0); while n >= 1024.0 && i < 3 { n /= 1024.0; i += 1; }
    format!("{:.*} {}", if n < 10.0 { 2 } else if n < 100.0 { 1 } else { 0 }, n, u[i])
}
pub fn speed(n: f64) -> String { bytes(n) + "/s" }
pub fn duration(ms: i64) -> String { let s = (ms / 1000).max(0); let (h, m, s) = (s / 3600, s % 3600 / 60, s % 60); if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") } }
pub fn is_hex(c: char) -> bool { c.is_ascii_hexdigit() }
/// "C:\\Programs\\app.exe" → "app.exe"
pub fn file_name(p: &str) -> &str { p.rsplit(['\\', '/']).next().unwrap_or(p) }
pub fn plural(n: usize, one: &str) -> String { if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") } }
