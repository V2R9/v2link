//! V2Link for Chrome talks to this program through the browser ("native messaging"): one engine of its own for each browser, which ends with it.
use super::sys::*;
use super::{core, net, netstat};
use crate::logic::json::*;
use std::io::{Read, Write};
use std::process::Child;
pub fn is_launch(a: &[String]) -> bool { a.iter().any(|x| x.to_lowercase().starts_with("chrome-extension://")) }
fn log_file() -> std::path::PathBuf { paths().logs.join("chrome-xray.log") }
pub fn run() {
    let (mut i, mut o) = (std::io::stdin().lock(), std::io::stdout().lock()); let mut p: Option<Child> = None;
    loop {
        let mut n = [0u8; 4]; if i.read_exact(&mut n).is_err() { break; } let n = u32::from_le_bytes(n) as usize; if n == 0 || n > 16 << 20 { break; } let mut b = vec![0u8; n]; if i.read_exact(&mut b).is_err() { break; }
        let m: Value = serde_json::from_slice(&b).unwrap_or(Value::Null); let mut r = one(&m, &mut p); r.put("id", m.at("id").clone()); let t = r.to_string(); if o.write_all(&(t.len() as u32).to_le_bytes()).and_then(|_| o.write_all(t.as_bytes())).and_then(|_| o.flush()).is_err() { break; }
    }
    stop(&mut p);
}
fn stop(p: &mut Option<Child>) { if let Some(mut c) = p.take() { let _ = c.kill(); let _ = c.wait(); } let f = paths().run.join("chrome-xray.pid"); if let Some(id) = std::fs::read_to_string(&f).ok().and_then(|t| t.trim().parse().ok()) { if image(id).map_or(false, |i| i.eq_ignore_ascii_case(&s(&super::sys::xray()))) { let mut k = cmd("taskkill.exe"); k.args(["/F", "/PID", &id.to_string()]); let _ = super::sys::run(k, 5000); } } let _ = std::fs::remove_file(f); }
fn one(m: &Value, p: &mut Option<Child>) -> Value {
    match m.s("cmd") {
        "start" => { stop(p); start(m.s("config"), p).map_or_else(|e| json!({ "ok": false, "error": e }), |id| json!({ "ok": true, "pid": id })) } "stop" => { stop(p); json!({ "ok": true }) } "status" => json!({ "ok": true, "running": p.as_mut().map_or(false, |c| matches!(c.try_wait(), Ok(None))) }),
        "ping" => json!({ "ok": true, "dir": s(&core_dir()), "xray": xray().exists(), "version": core::version().map_or(String::new(), |v| format!("Xray {v}")), "desktop": true, "app": VERSION }), "log" => json!({ "ok": true, "log": tail(&log_file(), 60) }),
        "tcping" => { let l = m.a("targets").iter().map(|t| (t.text("id"), t.s("host").to_string(), t.i("port") as u16)).collect(); json!({ "ok": true, "results": net::tcping(l, 4000, |_, _| {}) }) } c => json!({ "ok": false, "error": format!("unknown cmd: {c}") }),
    }
}
fn start(cfg: &str, p: &mut Option<Child>) -> Result<u32, String> {
    if !xray().exists() { super::setup::unpack(); } if !xray().exists() { return Err("Xray core is missing. Open V2Link for Windows once to install it.".into()); }
    let j: Value = serde_json::from_str(cfg).unwrap_or(Value::Null); for i in j.a("inbounds") { let q = i.i("port"); if q > 0 && netstat::busy(q as u16) { return Err(format!("Port {q} is already in use by another app (maybe V2Link for Windows or v2rayN). Choose another port in the extension's Settings.")); } }
    let f = paths().run.join("chrome.json"); std::fs::write(&f, cfg).map_err(|e| e.to_string())?; let out = std::fs::File::create(log_file()).map_err(|e| e.to_string())?; let mut c = cmd(xray()); c.args(["run", "-c", &s(&f)]).current_dir(core_dir()).env("XRAY_LOCATION_ASSET", core_dir()).stdout(out.try_clone().map_err(|e| e.to_string())?).stderr(out); let mut k = c.spawn().map_err(|e| e.to_string())?; let id = k.id(); adopt(id);
    if wait(id, 1200) { let code = k.wait().ok().and_then(|x| x.code()).unwrap_or(-1); let t = tail(&log_file(), 12); let l: Vec<&str> = t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("Xray ") && !l.starts_with("A unified") && !l.contains("Reading config")).collect(); return Err(format!("Xray exited (code {code}):\n{}", l[l.len().saturating_sub(6)..].join("\n"))); } let _ = std::fs::write(paths().run.join("chrome-xray.pid"), id.to_string()); *p = Some(k); Ok(id)
}
