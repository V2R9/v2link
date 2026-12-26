//! How much data each program used, day by day, counted while V2Link runs. As administrator the numbers are exact (see traffic.rs); without
//! these rights they are an estimate from what a program moved through its sockets while it had a connection to the internet.
use super::programs::{is_own, name, path_of};
use super::sys::{local, log, paths, write_atomic};
use super::{netstat, timer, traffic};
use crate::logic::common::now;
use crate::logic::json::*;
use crate::logic::text::file_name;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::System::Threading::*;

/// down, up, and how much of it was only estimated
type Sum = [u64; 3];
static DAYS: Mutex<Option<BTreeMap<String, HashMap<String, Sum>>>> = Mutex::new(None);
static SAVED: AtomicI64 = AtomicI64::new(0);
static ASKED: AtomicI64 = AtomicI64::new(0);
fn file() -> std::path::PathBuf { paths().data.join("data.json") }
fn day(back: i64) -> String { let t = local(now() - back * 86_400_000); format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay) }
pub fn start() {
    let v: Value = std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null); let first = day(35); let mut m = BTreeMap::new(); if let Some(o) = v.as_object() { for (d, x) in o { if *d >= first { m.insert(d.clone(), x.as_object().map_or(HashMap::new(), |l| l.iter().map(|(k, a)| (k.clone(), [a.f("0") as u64, a.f("1") as u64, a.f("2") as u64])).collect())); } } }
    *DAYS.lock().unwrap() = Some(m); timer::every("data", 500, || { tick(); 4000 });
}
fn tick() {
    if !traffic::running() && now() - ASKED.load(Relaxed) > 60_000 { ASKED.store(now(), Relaxed); if super::sys::is_admin() { traffic::start(); } } let exact = traffic::running(); let used = if exact { traffic::take() } else { estimate() }; if used.is_empty() { return; }
    let mut g = DAYS.lock().unwrap(); let Some(m) = g.as_mut() else { return }; let d = m.entry(day(0)).or_default(); for (k, (a, b)) in used { let x = d.entry(k).or_default(); x[0] += a; x[1] += b; if !exact { x[2] += a + b; } } let first = day(35); m.retain(|k, _| *k >= first); drop(g); if now() - SAVED.load(Relaxed) > 60_000 { save(); }
}
fn save() { SAVED.store(now(), Relaxed); let t = { let g = DAYS.lock().unwrap(); let Some(m) = g.as_ref() else { return }; let mut o = Map::new(); for (d, l) in m { let mut q = Map::new(); for (k, x) in l { if x[0] + x[1] > 20_000 { q.insert(k.clone(), json!(x)); } } o.insert(d.clone(), Value::Object(q)); } Value::Object(o).to_string() }; if let Err(e) = write_atomic(&file(), &t) { log(format!("[DataUse] {e}")); } }
pub fn stop() { save(); traffic::stop(); }

/// what each process moved through its sockets since the last look
#[derive(Default)] struct Meter(HashMap<u32, (u64, Instant)>);
fn moved(pid: u32) -> Option<u64> { unsafe { let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?; let mut c = IO_COUNTERS::default(); let r = GetProcessIoCounters(h, &mut c); let _ = CloseHandle(h); r.ok()?; Some(c.OtherTransferCount) } }
impl Meter {
    fn take(&mut self) -> HashMap<String, (u64, f64)> {
        let on = netstat::online(); let mut out: HashMap<String, (u64, f64)> = HashMap::new(); for (pid, key) in &on { let Some(n) = moved(*pid) else { continue }; if let Some((old, t)) = self.0.get(pid) { let s = t.elapsed().as_secs_f64(); if s > 0.2 && n >= *old { let x = out.entry(key.clone()).or_default(); x.0 += n - old; x.1 += (n - old) as f64 / s; } } self.0.insert(*pid, (n, Instant::now())); }
        self.0.retain(|p, v| on.contains_key(p) || match moved(*p) { Some(n) => { *v = (n, Instant::now()); true } None => false }); out // a program without a connection right now: whatever it does meanwhile is not internet traffic
    }
}
static COUNT: Mutex<Option<Meter>> = Mutex::new(None);
static LIVE: Mutex<Option<(Meter, Instant, HashMap<String, (f64, f64)>)>> = Mutex::new(None);
static CARDS: Mutex<(u64, u64)> = Mutex::new((0, 0));
/// bytes that the real network cards received and sent
fn cards() -> (u64, u64) { let mut s = (0, 0); for c in super::links::cards().into_iter().filter(|c| c.up && c.gateway && !c.virt) { let mut r = MIB_IF_ROW2 { InterfaceIndex: c.index, ..Default::default() }; if unsafe { GetIfEntry2(&mut r) }.is_ok() { s.0 += r.InOctets; s.1 += r.OutOctets; } } s }
/// all programs together never used more than the network cards moved
fn estimate() -> HashMap<String, (u64, u64)> {
    let used = COUNT.lock().unwrap().get_or_insert_default().take(); let c = cards(); let old = std::mem::replace(&mut *CARDS.lock().unwrap(), c); let (down, up) = (c.0.saturating_sub(old.0), c.1.saturating_sub(old.1)); if old == (0, 0) || down + up == 0 { return HashMap::new(); }
    let l: Vec<(String, u64)> = used.into_iter().filter(|x| x.1 .0 > 0 && !is_own(path_of(&x.0))).map(|(k, v)| (k, v.0)).collect(); let all: f64 = l.iter().map(|x| x.1 as f64).sum(); let part = if all > (down + up) as f64 { (down + up) as f64 / all } else { 1.0 }; let share = down as f64 / (down + up) as f64; l.into_iter().map(|(k, n)| { let n = n as f64 * part; (k, ((n * share) as u64, (n * (1.0 - share)) as u64)) }).collect()
}
/// bytes per second of every program that is online: exact as administrator, otherwise an estimate (then all of it is "down")
pub fn rates() -> HashMap<String, (f64, f64)> {
    if traffic::running() { return traffic::rates(); } let mut g = LIVE.lock().unwrap(); let l = g.get_or_insert_with(|| (Meter::default(), Instant::now() - std::time::Duration::from_secs(60), HashMap::new())); let t = l.1.elapsed().as_millis(); if t < 1200 { return l.2.clone(); } l.1 = Instant::now(); let r = l.0.take(); l.2 = if t > 30_000 { HashMap::new() } else { r.into_iter().filter(|x| x.1 .1 > 200.0 && !is_own(path_of(&x.0))).map(|(k, v)| (k, (v.1, 0.0))).collect() }; l.2.clone()
}

#[derive(Clone, Default)] pub struct Row { pub key: String, pub name: String, pub file: String, pub down: u64, pub up: u64, pub about: bool, pub days: Vec<u64> }
#[derive(Clone, Default)] pub struct Use { pub since: String, pub exact: bool, pub rows: Vec<Row> }
/// for today (1) or the last days
pub fn get(days: usize) -> Use {
    let days = days.clamp(1, 31); let keys: Vec<String> = (0..days).map(|i| day((days - 1 - i) as i64)).collect(); let g = DAYS.lock().unwrap(); let Some(m) = g.as_ref() else { return Use::default() }; let mut s: HashMap<&str, (Sum, Vec<u64>)> = HashMap::new();
    for (i, d) in keys.iter().enumerate() { if let Some(l) = m.get(d) { for (k, x) in l { let e = s.entry(k).or_insert_with(|| ([0; 3], vec![0; days])); for j in 0..3 { e.0[j] += x[j]; } e.1[i] += x[0] + x[1]; } } } let since = m.keys().next().cloned().unwrap_or_default(); let mut l: Vec<(String, Sum, Vec<u64>)> = s.into_iter().map(|(k, (a, b))| (k.to_string(), a, b)).collect(); drop(g); l.sort_by_key(|x| std::cmp::Reverse(x.1[0] + x.1[1])); l.truncate(200);
    Use { since, exact: traffic::running(), rows: l.into_iter().map(|(k, x, d)| Row { name: name(&k), file: file_name(path_of(&k)).into(), key: k, down: x[0], up: x[1], about: x[2] > (x[0] + x[1]) / 20, days: d }).collect() }
}
/// every program that used something today: (down now, up now, down today, up today)
pub fn live() -> HashMap<String, [f64; 4]> { let r = rates(); let mut out: HashMap<String, [f64; 4]> = HashMap::new(); { let g = DAYS.lock().unwrap(); if let Some(d) = g.as_ref().and_then(|m| m.get(&day(0))) { let mut l: Vec<_> = d.iter().collect(); l.sort_by_key(|x| std::cmp::Reverse(x.1[0] + x.1[1])); for (k, x) in l.into_iter().take(250) { out.insert(k.clone(), [0.0, 0.0, x[0] as f64, x[1] as f64]); } } } for (k, v) in r { if is_own(path_of(&k)) { continue; } let e = out.entry(k).or_default(); e[0] = v.0; e[1] = v.1; } out }
