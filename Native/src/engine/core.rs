//! The engine (Xray): starting it, watching it, giving it new rules while it runs, and ending it.
use super::sys::*;
use super::{http, netstat, sysproxy};
use crate::app::{self, Ev};
use crate::logic::json::*;
use crate::logic::parser::Res;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::NetworkManagement::IpHelper::*;

struct Run { child: Child, pid: u32, mode: String, metrics: i64, since: i64, over: Arc<AtomicBool> }
static R: Mutex<Option<Run>> = Mutex::new(None);
static SAID: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// the network card of Whole PC mode
pub fn card_name() -> &'static str { if apart().is_some() { "V2Link Test" } else { "V2Link" } }
/// for tests beside a V2Link that is in use: a card of its own, for these addresses only (V2LINK_TUN=198.18.0.0/15), so the other one keeps its traffic
fn apart() -> Option<String> { std::env::var("V2LINK_TUN").ok().filter(|_| paths().alone) }
fn set_apart(cfg: String) -> String { let Some(net) = apart() else { return cfg }; let Ok(mut c) = serde_json::from_str::<Value>(&cfg) else { return cfg }; for i in c.list("inbounds") { if i.s("protocol") == "tun" { i.del("settings.dns"); i.put("settings.name", card_name()); i.put("settings.desc", card_name()); i.put("settings.gateway", json!(["172.29.0.1/30"])); i.put("settings.autoSystemRoutingTable", json!([net])); } } c.to_string() }

pub fn access_log() -> PathBuf { paths().run.join("access.log") }
pub fn error_log() -> PathBuf { paths().logs.join("xray.log") }
pub fn pid() -> u32 { R.lock().unwrap().as_ref().map_or(0, |r| r.pid) }
pub fn running() -> bool { pid() != 0 }
/// (mode, since when, process)
pub fn status() -> Option<(String, i64, u32)> { R.lock().unwrap().as_ref().map(|r| (r.mode.clone(), r.since, r.pid)) }
fn tool(args: &[&str]) -> std::process::Command { let mut c = cmd(xray()); c.args(args).current_dir(core_dir()).env("XRAY_LOCATION_ASSET", core_dir()); c }
pub fn version() -> Option<String> { if !xray().exists() { return None; } let (_, t) = run(tool(&["version"]), 8000).ok()?; Some(t.lines().next()?.split(' ').nth(1).unwrap_or("?").to_string()) }

/// mode: "proxy" (Windows' proxy setting), "tun" (a virtual network card) or "manual" (only the ports)
pub fn start(cfg: &str, mode: &str, ports: [i64; 3], bypass: &str) -> Res<(i64, u32)> {
    stop(); let tun = mode == "tun"; if tun { card_away(card_name(), 5000); } if !xray().exists() { return Err("The engine is missing. Open Settings → Engine and download it.".into()); }
    if tun { if !is_admin() { return Err("Whole PC mode needs administrator rights.".into()); } if !core_dir().join("wintun.dll").exists() { return Err("wintun.dll is missing. Open Settings → Engine and download it.".into()); } }
    for p in ports { if p > 0 && netstat::busy(p as u16) { return Err(format!("Port {p} is already in use by another program. Change it in Settings.")); } }
    let file = paths().run.join("config.json"); let cfg = set_apart(cfg.replace("__ACCESS_LOG__", &json_text(&s(&access_log())))); std::fs::write(&file, cfg).map_err(|e| e.to_string())?; let _ = std::fs::remove_file(access_log()); let log_file = error_log(); if std::fs::metadata(&log_file).map_or(false, |m| m.len() > 4_000_000) { let end = tail(&log_file, 3000); let _ = std::fs::write(&log_file, end); }
    let (r, w) = std::io::pipe().map_err(|e| e.to_string())?; let mut c = tool(&["run", "-c", &s(&file)]); c.env("GOGC", "50").stdout(w.try_clone().map_err(|e| e.to_string())?).stderr(w); SAID.lock().unwrap().clear();
    let child = c.spawn().map_err(|e| format!("The engine could not be started: {e}"))?; drop(c); let id = child.id(); adopt(id); let over = Arc::new(AtomicBool::new(false)); go(move || listen(r)); let since = crate::logic::common::now(); *R.lock().unwrap() = Some(Run { child, pid: id, mode: mode.into(), metrics: ports[2], since, over: over.clone() });
    // until it listens, or has ended. Reading the lists of sites takes a while on a busy PC
    let t = Instant::now(); let mut dead = false; while t.elapsed() < Duration::from_secs(30) { if wait(id, 120) { dead = true; break; } if netstat::busy(ports[0] as u16) && (!tun || t.elapsed().as_millis() > 1500) { break; } }
    if dead { over.store(true, Ordering::Relaxed); let mut g = R.lock().unwrap(); if g.as_ref().map_or(false, |r| r.pid == id) { *g = None; } drop(g); nap(100); return Err(format!("The engine stopped: {}", last_error())); }
    if mode == "proxy" { sysproxy::set(&format!("127.0.0.1:{}", ports[1]), bypass); } log(format!("Core started (mode {mode}, pid {id})"));
    let o = over.clone(); go(move || { wait(id, u32::MAX); if o.load(Ordering::Relaxed) { return; } { let mut g = R.lock().unwrap(); if g.as_ref().map_or(true, |r| r.pid != id) { return; } *g = None; } sysproxy::restore(); nap(200); let e = last_error(); log(format!("Core exited unexpectedly: {e}")); app::event(Ev::CoreExit(e)); }); if tun { go(move || watch_card(id, over)); } Ok((since, id))
}
pub fn stop() {
    let r = R.lock().unwrap().take(); sysproxy::restore(); let Some(mut r) = r else { return }; r.over.store(true, Ordering::Relaxed); let _ = r.child.kill(); let _ = r.child.wait(); let _ = std::fs::remove_file(access_log()); log("Core stopped");
}
fn listen(r: std::io::PipeReader) {
    let mut out = std::fs::OpenOptions::new().append(true).create(true).share_mode(7).open(error_log()).ok();
    for l in BufReader::new(r).split(b'\n') { let Ok(l) = l else { return }; if l.windows(23).any(|w| w == b"find local process name ") || l.windows(23).any(|w| w == b"find local process name:") { continue; } // said for every connection that ended before it was looked up
        if let Some(f) = &mut out { let _ = f.write_all(&[&l[..], b"\n"].concat()); } let mut q = SAID.lock().unwrap(); q.push_back(String::from_utf8_lossy(&l).trim().to_string()); if q.len() > 40 { q.pop_front(); } }
}
pub fn last_error() -> String { let q = SAID.lock().unwrap(); let l: Vec<&String> = q.iter().filter(|l| !l.is_empty() && !l.starts_with("Xray ") && !l.starts_with("A unified platform") && !l.contains("Reading config")).collect(); let t = l[l.len().saturating_sub(6)..].iter().map(|x| x.as_str()).collect::<Vec<_>>().join("\n"); if t.is_empty() { "no output (see Logs)".into() } else { t } }
fn json_text(s: &str) -> String { s.replace('\\', "\\\\").replace('"', "\\\"") }

/// the engine's counters: { inbound, outbound, observatory }
pub fn stats() -> Option<Value> {
    let port = R.lock().unwrap().as_ref()?.metrics; let t = http::local(port, "/debug/vars")?; let part = |k: &str| t.find(&format!("\"{k}\":")).and_then(|i| serde_json::Deserializer::from_str(&t[i + k.len() + 3..]).into_iter::<Value>().next()?.ok()); let mut st = part("stats")?; if !st.is_object() { return None; } if let Some(o) = part("observatory") { if o.is_object() { st.put("observatory", o); } } Some(st)
}

/// New rules, and the ways out that only they use, for the running engine. What is open stays open.
pub fn reroute(api: i64, routing: &Value, add: &[Value], remove: Vec<String>) -> Res<()> {
    let me = pid(); if me == 0 { return Err("Not connected".into()); } let server = format!("--server=127.0.0.1:{api}");
    let call = |what: &str, arg: &str, server: &str| -> Res<()> { let (code, t) = run(tool(&["api", what, server, "-timeout", "30", arg]), 45_000).map_err(|_| "The engine did not answer")?; if code == 0 { Ok(()) } else { Err(t.trim().to_string()) } };
    let n = crate::logic::common::now(); let file = |name: &str, v: &Value| -> Res<String> { let f = paths().run.join(format!("{name}{n}.json")); std::fs::write(&f, v.to_string()).map_err(|e| e.to_string())?; Ok(s(&f)) }; let rules = file("routes", &json!({ "routing": routing }))?; let more = if add.is_empty() { None } else { Some(file("add", &json!({ "outbounds": add }))?) };
    // side by side: on a busy PC each takes a second or two. Should the rules be first, connections use the first server for that moment
    let r = std::thread::scope(|t| { let a = more.as_ref().map(|f| t.spawn(|| call("ado", f, &server))); let b = call("adrules", &rules, &server); let a = a.map_or(Ok(()), |h| h.join().unwrap_or(Err("failed".into()))); a.and(b) });
    let _ = std::fs::remove_file(&rules); if let Some(f) = &more { let _ = std::fs::remove_file(f); } r?; // they can hold server keys
    if !remove.is_empty() { go(move || { nap(4000); for t in remove { if pid() == me { let _ = run(tool(&["api", "rmo", &format!("--server=127.0.0.1:{api}"), "-timeout", "30", &t]), 45_000); } } }); } log(if add.is_empty() { "Rules changed without reconnecting" } else { "New way out without reconnecting" }); Ok(())
}
/// makes a group of servers use this one ("" = let the engine choose again)
pub fn balancer(api: i64, tag: &str, target: &str) -> Res<()> { let s = format!("--server=127.0.0.1:{api}"); let mut a = vec!["api", "bo", &s, "-timeout", "10", "-b", tag]; if target.is_empty() { a.push("-r"); } else { a.push(target); } let (c, t) = run(tool(&a), 15_000)?; if c == 0 { Ok(()) } else { Err(t.trim().into()) } }

// ---------- the virtual network card of Whole PC mode ----------
/// 0: there is no such card, 1: it is on, more: it is there but not on
fn card(name: &str) -> i32 { unsafe { let mut row = MIB_IF_ROW2::default(); let n = wide(name); if ConvertInterfaceAliasToLuid(PCWSTR(n.as_ptr()), &mut row.InterfaceLuid).is_err() { return 0; } if GetIfEntry2(&mut row).is_ok() { row.OperStatus.0 } else { 0 } } }
pub fn card_up(name: &str) -> bool { card(name) == 1 }
/// Windows takes the card of an engine away a moment after that engine has ended. A new one with the same name, made in that time, goes with it.
pub fn card_away(name: &str, ms: u64) { if card(name) == 0 { return; } let t = Instant::now(); while (t.elapsed().as_millis() as u64) < ms && card(name) != 0 { nap(60); } nap(300); log(format!("The network card of the engine before was gone after {} ms", t.elapsed().as_millis())); }
/// The engine runs, but its card is gone: programs are online without the VPN, or not at all
fn watch_card(id: u32, over: Arc<AtomicBool>) {
    let since = Instant::now(); let (mut seen, mut gone, mut last) = (false, 0, Instant::now()); nap(2000);
    loop {
        nap(2500); if over.load(Ordering::Relaxed) || pid() != id { return; } let slept = last.elapsed().as_secs() > 12; last = Instant::now(); if slept { gone = -4; } // the PC has just woken up: its cards need some seconds
        if card_up(card_name()) { seen = true; gone = gone.min(0); continue; } if !seen { if since.elapsed().as_secs() < 60 { continue; } } else { gone += 1; if gone < 3 { continue; } }
        log(if seen { "The virtual network card has disappeared" } else { "The virtual network card did not appear" }); app::event(Ev::CardLost); return;
    }
}
