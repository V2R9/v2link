//! Which country an address belongs to, from the engine's own list (geoip.dat). The list is turned once into a small file whose
//! parts Windows only brings into memory when somebody looks something up there: the table itself costs next to nothing.
use super::sys::{core_dir, log, paths, wide};
use crate::logic::common::ip4;
use std::net::Ipv6Addr;
use std::sync::Mutex;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Memory::*;

struct Map { p: *const u8, len: usize }
unsafe impl Send for Map {}
impl Map { fn d(&self) -> &[u8] { unsafe { std::slice::from_raw_parts(self.p, self.len) } } }
impl Drop for Map { fn drop(&mut self) { unsafe { let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.p as *mut _ }); } } }
static T: Mutex<Option<Map>> = Mutex::new(None);
fn table() -> std::path::PathBuf { if paths().alone { paths().data.join("geo.table") } else { paths().local.join("geo.table") } }
const HEAD: usize = 16; const MARK: u32 = 0x3247_3256;

/// makes the small file when it is missing or older than the list
pub fn prepare() {
    let (src, dst) = (core_dir().join("geoip.dat"), table()); let time = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok(); let Some(t) = time(&src) else { return };
    if time(&dst).map_or(true, |d| d < t) { *T.lock().unwrap() = None; let w = std::time::Instant::now(); let Ok(b) = std::fs::read(&src) else { return }; let (o, n4, n6) = build(&b); drop(b); let tmp = dst.with_extension("tmp"); if std::fs::write(&tmp, &o).and_then(|_| std::fs::rename(&tmp, &dst)).is_err() { return; } log(format!("Country table made: {n4} + {n6} parts, {} KB, {} ms", o.len() / 1024, w.elapsed().as_millis())); }
    let mut g = T.lock().unwrap(); if g.is_none() { *g = open(&dst); }
}
fn open(p: &std::path::Path) -> Option<Map> {
    unsafe { let n = wide(&p.to_string_lossy()); let f = CreateFileW(PCWSTR(n.as_ptr()), GENERIC_READ.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok()?; let mut len = 0i64; let _ = GetFileSizeEx(f, &mut len); let m = CreateFileMappingW(f, None, PAGE_READONLY, 0, 0, None); let _ = CloseHandle(f); let m = m.ok()?; let v = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0); let _ = CloseHandle(m); if v.Value.is_null() { return None; } let x = Map { p: v.Value as *const u8, len: len as usize }; (x.len > HEAD && u32_at(x.d(), 0) == MARK).then_some(x) }
}
fn u32_at(d: &[u8], i: usize) -> u32 { u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) }
fn varint(d: &[u8], p: &mut usize) -> u64 { let (mut r, mut s) = (0u64, 0); while *p < d.len() { let b = d[*p]; *p += 1; r |= ((b & 127) as u64) << s; if b & 128 == 0 { break; } s += 7; } r }
/// the parts of a protobuf message: (field, number, bytes)
fn parts(d: &[u8], mut f: impl FnMut(u64, u64, &[u8])) { let mut p = 0; while p < d.len() { let k = varint(d, &mut p); match k & 7 { 0 => { let v = varint(d, &mut p); f(k >> 3, v, &[]); } 2 => { let n = varint(d, &mut p) as usize; let e = (p + n).min(d.len()); f(k >> 3, 0, &d[p..e]); p = e; } 1 => p += 8, 5 => p += 4, _ => return } } }
fn build(d: &[u8]) -> (Vec<u8>, usize, usize) {
    let (mut a, mut b): (Vec<(u32, u32, u16)>, Vec<(u64, u64, u16)>) = (vec![], vec![]);
    parts(d, |f, _, e| { if f != 1 { return; } let (mut code, mut rev) = (0u16, false); parts(e, |f, v, x| { if f == 1 && x.len() == 2 { code = (x[0].to_ascii_uppercase() as u16) << 8 | x[1].to_ascii_uppercase() as u16; } if f == 3 { rev = v != 0; } }); if code == 0 || rev { return; } // lists like "telegram" are no countries
        parts(e, |f, _, x| { if f != 2 { return; } let (mut ip, mut n): (&[u8], u32) = (&[], 0); parts(x, |f, v, y| { if f == 1 { ip = unsafe { std::mem::transmute::<&[u8], &[u8]>(y) }; } if f == 2 { n = v as u32; } }); if ip.len() == 4 { let m = if n == 0 { 0 } else { u32::MAX << (32 - n.min(32)) }; let s = u32::from_be_bytes(ip.try_into().unwrap()) & m; a.push((s, s | !m, code)); } else if ip.len() == 16 { let n = n.min(64); let m = if n == 0 { 0 } else { u64::MAX << (64 - n) }; let s = u64::from_be_bytes(ip[..8].try_into().unwrap()) & m; b.push((s, s | !m, code)); } }); });
    // one after the other without gaps: only where something begins is written down. Inside each other, the smaller one counts
    fn flat<N: Copy + Ord>(mut l: Vec<(N, N, u16)>, next: fn(N) -> Option<N>) -> Vec<(N, u16)> { l.sort_by(|x, y| x.0.cmp(&y.0).then(y.1.cmp(&x.1))); let mut o: Vec<(N, u16)> = vec![]; let mut st: Vec<(N, u16)> = vec![]; let put = |o: &mut Vec<(N, u16)>, s: N, c: u16| { if let Some(x) = o.last_mut() { if x.0 == s { x.1 = c; let n = o.len(); if n > 1 && o[n - 2].1 == c { o.pop(); } return; } if x.1 == c { return; } } o.push((s, c)); }; for (s, e, c) in l { while let Some((pe, _)) = st.last().copied() { if pe < s { st.pop(); if let Some(n) = next(pe) { put(&mut o, n, st.last().map_or(0, |x| x.1)); } } else { break; } } put(&mut o, s, c); st.push((e, c)); } while let Some((pe, _)) = st.pop() { if let Some(n) = next(pe) { put(&mut o, n, st.last().map_or(0, |x| x.1)); } } o }
    let (a, b) = (flat(a, |x: u32| x.checked_add(1)), flat(b, |x: u64| x.checked_add(1))); let mut o = Vec::with_capacity(HEAD + a.len() * 6 + b.len() * 10); for v in [MARK, a.len() as u32, b.len() as u32, 0] { o.extend(v.to_le_bytes()); } for x in &a { o.extend(x.0.to_le_bytes()); } for x in &a { o.extend(x.1.to_le_bytes()); } for x in &b { o.extend(x.0.to_le_bytes()); } for x in &b { o.extend(x.1.to_le_bytes()); } (o, a.len(), b.len())
}
/// "DE", "LAN" for this PC and the home network, "" when nobody knows
pub fn of(ip: &str) -> String {
    let find = |start: usize, n: usize, size: usize, key: u64| -> String { let g = T.lock().unwrap(); let Some(m) = g.as_ref() else { return String::new() }; let d = m.d(); let at = |i: usize| -> u64 { let p = start + i * size; if size == 4 { u32_at(d, p) as u64 } else { u64::from_le_bytes(d[p..p + 8].try_into().unwrap()) } }; let (mut lo, mut hi) = (0, n); while lo < hi { let k = (lo + hi) / 2; if at(k) <= key { lo = k + 1; } else { hi = k; } } if lo == 0 { return String::new(); } let p = start + n * size + (lo - 1) * 2; let c = u16::from_le_bytes([d[p], d[p + 1]]); if c == 0 { String::new() } else { String::from_utf8_lossy(&c.to_be_bytes()).into_owned() } };
    let (n4, n6) = { let g = T.lock().unwrap(); match g.as_ref() { Some(m) => (u32_at(m.d(), 4) as usize, u32_at(m.d(), 8) as usize), None => (0, 0) } };
    if let Some(v) = ip4(ip) { let (a, b) = (v >> 24, v >> 16 & 255); if a == 10 || a == 127 || a == 192 && b == 168 || a == 172 && (16..32).contains(&b) || a == 169 && b == 254 { return "LAN".into(); } return if v == 0 || n4 == 0 { String::new() } else { find(HEAD, n4, 4, v as u64) }; }
    let Ok(v) = ip.split('%').next().unwrap().parse::<Ipv6Addr>() else { return String::new() }; if let Some(x) = v.to_ipv4_mapped() { return of(&x.to_string()); } let s = v.segments(); if v.is_loopback() || s[0] & 0xffc0 == 0xfe80 || s[0] & 0xfe00 == 0xfc00 { return "LAN".into(); } let k = u64::from_be_bytes(v.octets()[..8].try_into().unwrap()); if k == 0 || n6 == 0 { String::new() } else { find(HEAD + n4 * 6, n6, 8, k) }
}
