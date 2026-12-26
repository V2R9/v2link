//! Names of addresses, taken from Windows' own list of what programs asked for (nothing is sent anywhere). What nobody asked for by
//! name is looked up backwards, at the DNS server only: the usual way also asks every device at home.
use super::sys::{from_wide, go, wide};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Mutex, RwLock};
use windows::core::PCWSTR;
use crate::logic::common::now;

#[repr(C)] struct Entry { next: *mut Entry, name: *const u16, kind: u16, len: u16, flags: u32 }
/// the beginning of every DNS_RECORD; what follows depends on the kind
#[repr(C)] struct Rec { next: *mut Rec, name: *const u16, kind: u16, len: u16, flags: u32, ttl: u32, res: u32, data: [u8; 16] }
windows::core::link!("dnsapi.dll" "system" fn DnsGetCacheDataTable(list: *mut *mut Entry) -> i32);
windows::core::link!("dnsapi.dll" "system" fn DnsQuery_W(name: PCWSTR, kind: u16, options: u32, extra: *mut c_void, out: *mut *mut Rec, reserved: *mut c_void) -> i32);
windows::core::link!("dnsapi.dll" "system" fn DnsFree(p: *mut c_void, kind: i32));
static M: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);
static BACK: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
static AT: AtomicI64 = AtomicI64::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);
static QUIET: AtomicI64 = AtomicI64::new(0);
fn text(p: *const u16) -> String { if p.is_null() { return String::new(); } unsafe { let mut n = 0; while *p.add(n) != 0 && n < 300 { n += 1; } String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) } }

fn known(ip: &str) -> Option<String> { M.read().unwrap().as_ref()?.get(ip).cloned() }
/// the name if it is known; otherwise "" now, and Windows is asked in the background
pub fn of(ip: &str) -> String { if ip.is_empty() { return String::new(); } if let Some(n) = known(ip) { return n; } if now() - AT.load(Ordering::Relaxed) > 3000 && !BUSY.load(Ordering::Relaxed) { go(read); } String::new() }
/// for a question that can wait: Windows' list is read every eight seconds at most
pub fn later(ip: &str) -> String { known(ip).unwrap_or_else(|| if now() - AT.load(Ordering::Relaxed) < 8000 { String::new() } else { of(ip) }) }
/// reads Windows' list again, unless that was a moment ago
pub fn read() {
    if now() - AT.load(Ordering::Relaxed) < 3000 || BUSY.swap(true, Ordering::AcqRel) { return; } let mut m = M.read().unwrap().clone().unwrap_or_default(); if m.len() > 6000 { m.clear(); }
    unsafe {
        let mut e: *mut Entry = std::ptr::null_mut(); if DnsGetCacheDataTable(&mut e) != 0 { while !e.is_null() { let x = &*e; if (x.kind == 1 || x.kind == 28) && !x.name.is_null() {
            let mut r: *mut Rec = std::ptr::null_mut(); if DnsQuery_W(PCWSTR(x.name), x.kind, 0x10 | 0x8000, std::ptr::null_mut(), &mut r, std::ptr::null_mut()) == 0 { let name = text(x.name).to_lowercase(); let mut p = r; while !p.is_null() { let q = &*p; if q.kind == 1 { m.insert(std::net::Ipv4Addr::from([q.data[0], q.data[1], q.data[2], q.data[3]]).to_string(), name.clone()); } else if q.kind == 28 { m.insert(std::net::Ipv6Addr::from(q.data).to_string(), name.clone()); } p = q.next; } if !r.is_null() { DnsFree(r as *mut c_void, 1); } } }
            let n = x.next; DnsFree(x.name as *mut c_void, 0); DnsFree(e as *mut c_void, 0); e = n; } }
    }
    *M.write().unwrap() = Some(m); AT.store(now(), Ordering::Relaxed); BUSY.store(false, Ordering::Release);
}
/// names for many addresses. quick: only what Windows knows already
pub fn many(l: &[String], quick: bool) -> HashMap<String, String> {
    read(); let mut out = HashMap::new(); let mut left = vec![]; { let mut b = BACK.lock().unwrap(); let b = b.get_or_insert_default(); if b.len() > 6000 { b.clear(); } for ip in l.iter().take(300) { if let Some(n) = known(ip) { out.insert(ip.clone(), n); } else if let Some(n) = b.get(ip) { out.insert(ip.clone(), n.clone()); } else { left.push(ip.clone()); } } } if quick || left.is_empty() || now() < QUIET.load(Ordering::Relaxed) { return out; }
    left.truncate(24); let (t, r) = std::sync::mpsc::channel(); let q = std::sync::Arc::new(Mutex::new(left)); for _ in 0..4 { let (t, q) = (t.clone(), q.clone()); go(move || loop { let Some(ip) = q.lock().unwrap().pop() else { return }; let n = backwards(&ip); if t.send((ip, n)).is_err() { return; } }); } drop(t);
    let end = std::time::Instant::now() + std::time::Duration::from_millis(9000); let mut any = false; while let Ok((ip, n)) = r.recv_timeout(end.saturating_duration_since(std::time::Instant::now()).min(std::time::Duration::from_millis(3000))) { any = true; BACK.lock().unwrap().get_or_insert_default().insert(ip.clone(), n.clone()); out.insert(ip, n); } if !any { QUIET.store(now() + 600_000, Ordering::Relaxed); } out // this DNS server doesn’t answer such questions: left alone for ten minutes
}
fn backwards(ip: &str) -> String {
    let n = match ip.parse::<std::net::IpAddr>() { Ok(std::net::IpAddr::V4(a)) => { let o = a.octets(); format!("{}.{}.{}.{}.in-addr.arpa", o[3], o[2], o[1], o[0]) } Ok(std::net::IpAddr::V6(a)) => a.octets().iter().rev().map(|x| format!("{:x}.{:x}.", x & 15, x >> 4)).collect::<String>() + "ip6.arpa", Err(_) => return String::new() }; let w = wide(&n);
    unsafe { let mut r: *mut Rec = std::ptr::null_mut(); if DnsQuery_W(PCWSTR(w.as_ptr()), 12, 0x8C0, std::ptr::null_mut(), &mut r, std::ptr::null_mut()) != 0 || r.is_null() { return String::new(); } let mut p = r; let mut o = String::new(); while !p.is_null() { let q = &*p; if q.kind == 12 { o = text(usize::from_ne_bytes(q.data[..8].try_into().unwrap()) as *const u16); break; } p = q.next; } DnsFree(r as *mut c_void, 1); o }
}
#[allow(dead_code)] fn _w() { from_wide(&[]); }
