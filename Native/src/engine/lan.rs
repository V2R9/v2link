//! Networks with their own host: a second engine (Xray) beside the VPN's. And small things around the router and the address of this PC.
use super::sys::*;
use super::{http, links, setup, timer};
use crate::logic::json::*;
use crate::logic::parser::Res;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::process::Child;
use std::sync::Mutex;
use std::time::Duration;
use windows::core::BSTR;
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::System::Com::*;

struct Run { child: Child, pid: u32, port: i64, tun: bool }
static R: Mutex<Option<Run>> = Mutex::new(None); static SAID: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
pub const PORTS: [i64; 3] = [10820, 10821, 10822];
pub fn log_file() -> std::path::PathBuf { paths().logs.join("lan.log") }
/// (is it running, with a network card)
pub fn status() -> (bool, bool) { R.lock().unwrap().as_ref().map_or((false, false), |r| (true, r.tun)) }
fn tool(args: &[&str]) -> std::process::Command { let mut c = cmd(xray()); c.args(args).current_dir(core_dir()).env("XRAY_LOCATION_ASSET", core_dir()).env("GOGC", "50"); c }
pub fn start(cfg: &Value, port: i64, tun: bool) -> Res<()> {
    stop(); if !xray().exists() { return Err("The engine is missing. Open Settings → Engine and download it.".into()); } if tun && !is_admin() { return Err("The LAN card needs administrator rights.".into()); } let f = paths().run.join("lan.json"); std::fs::write(&f, serde_json::to_string_pretty(cfg).unwrap()).map_err(|e| e.to_string())?; if std::fs::metadata(log_file()).map_or(false, |m| m.len() > 2_000_000) { let _ = std::fs::remove_file(log_file()); }
    let (r, w) = std::io::pipe().map_err(|e| e.to_string())?; let mut c = tool(&["run", "-c", &s(&f)]); c.stdout(w.try_clone().map_err(|e| e.to_string())?).stderr(w); SAID.lock().unwrap().clear(); let child = c.spawn().map_err(|e| e.to_string())?; drop(c); let id = child.id(); adopt(id); go(move || listen(r)); *R.lock().unwrap() = Some(Run { child, pid: id, port, tun });
    if wait(id, if tun { 4500 } else { 1800 }) { *R.lock().unwrap() = None; nap(100); return Err(format!("V2Link LAN stopped: {}", last_error())); } log(format!("LAN started (pid {id}, card {})", if tun { "on" } else { "off" }));
    go(move || { wait(id, u32::MAX); { let mut g = R.lock().unwrap(); if g.as_ref().map_or(true, |r| r.pid != id) { return; } *g = None; } nap(200); let e = last_error(); log(format!("LAN exited unexpectedly: {e}")); crate::pages::lan::host_gone(e); }); Ok(())
}
pub fn stop() { let Some(mut r) = R.lock().unwrap().take() else { return }; let _ = r.child.kill(); let _ = r.child.wait(); log("LAN stopped"); }
fn listen(r: std::io::PipeReader) { let mut out = std::fs::OpenOptions::new().append(true).create(true).share_mode(7).open(log_file()).ok(); for l in BufReader::new(r).split(b'\n') { let Ok(l) = l else { return }; if let Some(f) = &mut out { let _ = f.write_all(&[&l[..], b"\n"].concat()); } let mut q = SAID.lock().unwrap(); q.push_back(String::from_utf8_lossy(&l).trim().to_string()); if q.len() > 40 { q.pop_front(); } } }
fn last_error() -> String { let q = SAID.lock().unwrap(); let l: Vec<&str> = q.iter().map(|l| l.as_str()).filter(|l| !l.is_empty() && !l.starts_with("Xray ") && !l.starts_with("A unified") && !l.contains("Reading config")).collect(); if l.is_empty() { "no output".into() } else { l[l.len().saturating_sub(4)..].join("\n") } }
/// how much each member moved
pub fn stats() -> Option<Value> { let p = R.lock().unwrap().as_ref()?.port; let v: Value = serde_json::from_str(&http::local(p, "/debug/vars")?).ok()?; Some(v.at("stats").clone()) }

/// a new pair of keys: (private, public)
pub fn keys() -> Res<(String, String)> { let (_, t) = run(tool(&["x25519"]), 8000)?; let get = |l: &[&str]| t.lines().find_map(|x| { let x = x.trim_start(); l.iter().any(|k| x.to_lowercase().starts_with(k)).then(|| x.split_once(':').map(|y| y.1.trim().to_string())).flatten() }).filter(|x| !x.is_empty()); match (get(&["privatekey", "private key"]), get(&["password", "publickey", "public key"])) { (Some(a), Some(b)) => Ok((a, b)), _ => Err(format!("Could not create keys: {}", t.trim())) } }
/// this PC on its home network
pub fn local_ip() -> Option<String> { let i = links::main_index(); links::all().into_iter().find(|l| l.index == i).map(|l| l.ip) }
/// the address the internet sees, asked without the VPN's ports
pub fn public_ip() -> Option<String> { for u in ["https://api.ipify.org", "https://www.cloudflare.com/cdn-cgi/trace", "https://icanhazip.com"] { let Ok(r) = http::get(u, 0, 8000) else { continue }; let t = r.text(); let t = if u.ends_with("trace") { t.lines().find_map(|l| l.strip_prefix("ip=")).unwrap_or("").to_string() } else { t }; if t.trim().parse::<std::net::IpAddr>().is_ok() { return Some(t.trim().into()); } } None }
/// asks the router to send a port to this PC → (the router's address on the internet, this PC's)
pub fn upnp(port: u16, on: bool, kind: &'static str) -> Res<(String, String)> {
    let (t, r) = std::sync::mpsc::channel(); go(move || { let _ = t.send(setup::com(|| unsafe { ask(port as i32, on, kind) })); }); return r.recv_timeout(Duration::from_secs(15)).unwrap_or(Err("The router did not answer (UPnP). Forward the port by hand.".into()));
    unsafe fn ask(port: i32, on: bool, kind: &str) -> Res<(String, String)> {
        let no = |_| "The router refused the port forward (UPnP). Forward the port by hand.".to_string(); let silent = "Your router did not answer. Turn on UPnP in the router, or forward the port by hand."; let nat: IUPnPNAT = CoCreateInstance(&UPnPNAT, None, CLSCTX_ALL).map_err(no)?; let maps = nat.StaticPortMappingCollection().map_err(|_| silent)?; let k = BSTR::from(kind); let _ = maps.Remove(port, &k); if !on { return Ok(Default::default()); }
        let me = local_ip().ok_or("No network connection")?; let m = maps.Add(port, &k, port, &BSTR::from(me.as_str()), windows::Win32::Foundation::VARIANT_TRUE, &BSTR::from("V2Link LAN")).map_err(no)?; Ok((m.ExternalIPAddress().map_or(String::new(), |b| String::from_utf16_lossy(&b)), me))
    }
}
/// lets friends reach the hosting port through Windows Firewall
pub fn allow_port(port: i64, on: bool) { if !is_admin() { return; } let f = |a: &[&str]| { let mut c = cmd("netsh.exe"); c.args(["advfirewall", "firewall"]).args(a); let _ = run(c, 8000); }; f(&["delete", "rule", "name=V2Link LAN"]); if on { f(&["add", "rule", "name=V2Link LAN", "dir=in", "action=allow", "protocol=TCP", &format!("localport={port}"), &format!("program={}", s(&xray())), "enable=yes"]); } }
/// again and again while the page shows it, or friends use this PC
pub fn watch() { timer::every("lan-watch", 500, || { if !status().0 { return 0; } crate::pages::lan::poll(false); 3000 }); }
