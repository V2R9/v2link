//! What every program really sends to the internet and receives from it. Windows reports each piece of data together with the program it
//! belongs to (Event Tracing, Microsoft-Windows-Kernel-Network); that needs administrator rights. Traffic inside this PC and in the home
//! network doesn’t count, except what a program hands to V2Link's own ports: that is on its way to the internet.
use super::programs::{is_own, key};
use super::sys::{go, image, log, paths, wide};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows::Win32::System::Diagnostics::Etw::*;

const NET: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
#[derive(Default, Clone, Copy)] struct Sum { down: u64, up: u64, down_now: u64, up_now: u64 }
#[derive(Default)] struct St { paths: HashMap<u32, (Option<String>, Instant)>, sums: HashMap<String, Sum>, rates: HashMap<String, (f64, f64)>, at: Option<Instant> }
static L: Mutex<Option<St>> = Mutex::new(None);
static ON: AtomicBool = AtomicBool::new(false);
static TRACE: AtomicU64 = AtomicU64::new(0);
static PORTS: [AtomicU16; 4] = [const { AtomicU16::new(0) }; 4];
/// which program used a local port last: a connection is often over before anybody can look it up
static TCP: [AtomicU32; 65536] = [const { AtomicU32::new(0) }; 65536];
static UDP: [AtomicU32; 65536] = [const { AtomicU32::new(0) }; 65536];
pub fn running() -> bool { ON.load(Relaxed) }
pub fn pid_of(udp: bool, port: u16) -> u32 { (if udp { &UDP } else { &TCP })[port as usize].load(Relaxed) }
/// the local ports through which programs hand their traffic to V2Link
pub fn own_ports(l: &[i64]) { for (i, p) in PORTS.iter().enumerate() { p.store(l.get(i).copied().unwrap_or(0) as u16, Relaxed); } }
pub fn own_port(p: u16) -> bool { p != 0 && PORTS.iter().any(|x| x.load(Relaxed) == p) }

fn session() -> String { format!("V2Link traffic{}", paths().suffix) }
/// the settings of a session that hands its events over at once, with room for its name behind them
fn settings() -> Vec<u64> { let n = size_of::<EVENT_TRACE_PROPERTIES>() + 2 * (session().len() + 1); let mut b = vec![0u64; n / 8 + 1]; let p = unsafe { &mut *(b.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) }; p.Wnode.BufferSize = n as u32; p.Wnode.ClientContext = 1; p.Wnode.Flags = 0x20000; p.BufferSize = 64; p.MinimumBuffers = 8; p.MaximumBuffers = 64; p.LogFileMode = 0x100; p.FlushTimer = 1; p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32; b }
fn control(code: EVENT_TRACE_CONTROL) { let n = wide(&session()); let mut b = settings(); unsafe { let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), PCWSTR(n.as_ptr()), b.as_mut_ptr() as *mut _, code); } }
pub fn start() {
    if running() { return; } control(EVENT_TRACE_CONTROL_STOP); // one that a crash left behind
    unsafe {
        let n = wide(&session()); let mut b = settings(); let mut h = CONTROLTRACE_HANDLE::default(); let e = StartTraceW(&mut h, PCWSTR(n.as_ptr()), b.as_mut_ptr() as *mut _); if e.is_err() { if e != ERROR_ACCESS_DENIED { log(format!("Data counter: Windows said {}", e.0)); } return; }
        let e = EnableTraceEx2(h, &NET, 1, 4, 0x30, 0, 0, None); if e.is_err() { log(format!("Data counter: Windows said {} for its network events", e.0)); stop(); return; }
    }
    ON.store(true, Relaxed); go(listen);
}
fn listen() {
    unsafe { let mut n = wide(&session()); let mut f = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(n.as_mut_ptr()), ..Default::default() }; f.Anonymous1.ProcessTraceMode = 0x1000_0100; f.Anonymous2.EventRecordCallback = Some(record); let t = OpenTraceW(&mut f); if t.Value == u64::MAX { ON.store(false, Relaxed); return; } TRACE.store(t.Value, Relaxed); let _ = ProcessTrace(&[t], None, None); } // comes back when the session ends
    ON.store(false, Relaxed);
}
pub fn stop() { ON.store(false, Relaxed); control(EVENT_TRACE_CONTROL_STOP); let t = TRACE.swap(0, Relaxed); if t != 0 { unsafe { let _ = CloseTrace(PROCESSTRACE_HANDLE { Value: t }); } } }

/// an address on the internet: not this PC, not the home network, not everybody at once
fn far4(a: &[u8]) -> bool { !(a[0] == 0 || a[0] == 10 || a[0] == 127 || a[0] >= 224 || a[0] == 192 && a[1] == 168 || a[0] == 172 && (16..32).contains(&a[1]) || a[0] == 169 && a[1] == 254 || a[0] == 100 && (64..128).contains(&a[1])) }
fn far6(a: &[u8]) -> bool { a[0] & 0xE0 == 0x20 }
/// One piece of data. 10, 11, 42, 43: sent and received over IPv4 (TCP, UDP); 26, 27, 58, 59: over IPv6
unsafe extern "system" fn record(r: *mut EVENT_RECORD) {
    let r = &*r; let id = r.EventHeader.EventDescriptor.Id; let v4 = matches!(id, 10 | 11 | 42 | 43); if !v4 && !matches!(id, 26 | 27 | 58 | 59) { return; } let n = r.UserDataLength as usize; if n < if v4 { 20 } else { 44 } { return; }
    let d = std::slice::from_raw_parts(r.UserData as *const u8, n); let pid = u32::from_le_bytes(d[..4].try_into().unwrap()); let size = u32::from_le_bytes(d[4..8].try_into().unwrap()) as u64; if size == 0 || size > 0x400_0000 { return; } let w = if v4 { 4 } else { 16 }; let (a, b, p) = (&d[8..8 + w], &d[8 + w..8 + 2 * w], &d[8 + 2 * w..]);
    if !(if v4 { far4(a) || far4(b) } else { far6(a) || far6(b) }) { if !(if v4 { a[0] == 127 } else { a[..15].iter().all(|x| *x == 0) && a[15] == 1 }) { return; } if !own_port(u16::from_be_bytes([p[0], p[1]])) && !own_port(u16::from_be_bytes([p[2], p[3]])) { return; } } // nobody on the internet: only the way into V2Link's own ports counts
    let sent = matches!(id, 10 | 42 | 26 | 58); let mut g = L.lock().unwrap(); let s = g.get_or_insert_default(); let Some(path) = name(s, pid) else { return }; if sent { (if matches!(id, 42 | 58) { &UDP } else { &TCP })[u16::from_be_bytes([p[2], p[3]]) as usize].store(pid, Relaxed); } // what is sent has the local port second
    let x = s.sums.entry(path).or_default(); if sent { x.up += size; x.up_now += size; } else { x.down += size; x.down_now += size; }
}
/// the program of a process number; None for V2Link's own. Numbers are used again by others, so an answer holds for a while only
fn name(s: &mut St, pid: u32) -> Option<String> {
    let old = s.paths.get(&pid); if let Some((p, t)) = old { if t.elapsed().as_secs() < 20 { return p.clone(); } } let last = old.and_then(|x| x.0.clone()); // it has just ended; these are its last words
    let p = if pid == 4 { Some("System".to_string()) } else if pid < 4 { None } else { image(pid).map_or(last, |p| if is_own(&p) { None } else { Some(key(pid, &p)) }) }; if s.paths.len() > 3000 { s.paths.retain(|_, x| x.1.elapsed().as_secs() < 60); } s.paths.insert(pid, (p.clone(), Instant::now())); p
}
/// bytes of every program since the last call: (down, up)
pub fn take() -> HashMap<String, (u64, u64)> { let mut g = L.lock().unwrap(); let s = g.get_or_insert_default(); let r = s.sums.iter().filter(|x| x.1.down + x.1.up > 0).map(|(k, x)| (k.clone(), (x.down, x.up))).collect(); for x in s.sums.values_mut() { x.down = 0; x.up = 0; } if s.sums.len() > 800 { s.sums.retain(|_, x| x.down_now + x.up_now > 0); } r }
/// bytes per second of every program that moves something, as of the last second or two
pub fn rates() -> HashMap<String, (f64, f64)> { let mut g = L.lock().unwrap(); let s = g.get_or_insert_default(); let t = s.at.map_or(99.0, |t| t.elapsed().as_secs_f64()); if t < 1.0 { return s.rates.clone(); } s.at = Some(Instant::now()); s.rates = if t > 30.0 { HashMap::new() } else { s.sums.iter().filter(|x| x.1.down_now + x.1.up_now > 0).map(|(k, x)| (k.clone(), (x.down_now as f64 / t, x.up_now as f64 / t))).collect() }; for x in s.sums.values_mut() { x.down_now = 0; x.up_now = 0; } s.rates.clone() }
