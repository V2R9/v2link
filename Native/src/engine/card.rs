//! Power saving and TCP settings that can cost speed: read them, fix them, put them back. And weak internet mode: Windows' own downloads wait.
use super::sys::*;
use super::{guard, programs, timer};
use crate::logic::json::*;
use crate::logic::parser::Res;
use std::sync::Mutex;
const CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
/// value names that drivers use for "save power by slowing the network down", and what turns them off
const KNOWN: [(&str, u32); 11] = [("*EEE", 0), ("EEELinkAdvertisement", 0), ("EnableGreenEthernet", 0), ("GreenEthernet", 0), ("AdvancedEEE", 0), ("GigaLite", 0), ("PowerSavingMode", 0), ("AutoPowerSaveModeEnabled", 0), ("ULPMode", 0), ("*SelectiveSuspend", 0), ("PnPCapabilities", 24)];
fn file() -> std::path::PathBuf { paths().data.join("card.json") }
fn key_for(id: &str) -> Option<String> { reg_names(HKLM, CLASS).0.into_iter().filter(|n| n.len() == 4 && n.bytes().all(|c| c.is_ascii_digit())).map(|n| format!(r"{CLASS}\{n}")).find(|k| reg_text(HKLM, k, "NetCfgInstanceId").map_or(false, |v| v.eq_ignore_ascii_case(id))) }
/// as a text (most drivers) or as a number: (value, is a text)
fn value(k: &str, n: &str) -> Option<(String, bool)> { reg_text(HKLM, k, n).map(|t| (t, true)).or_else(|| reg_num(HKLM, k, n).map(|v| (v.to_string(), false))) }
#[derive(Clone, Copy, Default, Debug)] pub struct State { /** options that save power now, and how many there are */ pub saving: usize, pub can: usize, pub changed: bool, /** Windows' receive window grows as it should; None: not known */ pub window: Option<bool> }
pub fn get(id: &str) -> State {
    let mut s = State { changed: file().exists(), ..Default::default() }; if let Some(k) = key_for(id) { for (n, off) in KNOWN { if n == "PnPCapabilities" { continue; } if let Some((v, _)) = value(&k, n) { s.can += 1; if v.parse::<u32>().map_or(false, |v| v != off) { s.saving += 1; } } } }
    let mut c = cmd("netsh.exe"); c.args(["int", "tcp", "show", "global"]); if let Ok((_, t)) = run(c, 6000) { let t = t.to_lowercase(); s.window = if t.contains("highlyrestricted") || t.contains(": restricted") || t.lines().any(|l| (l.contains("auto-tuning") || l.contains("autotuning")) && l.contains("disabled")) { Some(false) } else if t.contains(": normal") || t.contains("experimental") { Some(true) } else { None }; } s
}
/// full: the card stops saving power; otherwise the values from before come back. The card starts again, so the internet is gone for a few seconds
pub fn power(id: &str, name: &str, full: bool) -> Res<()> {
    if !is_admin() { return Err("This needs administrator rights.".into()); } let k = key_for(id).ok_or("The settings of this network card were not found.")?; let set = |n: &str, v: &str, text: bool| if text { reg_set_text(HKLM, &k, n, v) } else { reg_set_num(HKLM, &k, n, v.parse().unwrap_or(0)) };
    if full { let mut old = json!({}); for (n, off) in KNOWN { if let Some((v, text)) = value(&k, n) { if v != off.to_string() { old.as_object_mut().unwrap().insert(n.into(), v.into()); set(n, &off.to_string(), text)?; } } } if !file().exists() { write_atomic(&file(), &json!({ "card": id, "values": old }).to_string())?; } }
    else if let Ok(t) = std::fs::read_to_string(file()) { let d: Value = serde_json::from_str(t.trim_start_matches('\u{feff}')).unwrap_or(Value::Null); if let Some(m) = d.at("values").as_object() { for (n, v) in m { let text = value(&k, n).map_or(true, |x| x.1); set(n, &say(v), text)?; } } let _ = std::fs::remove_file(file()); } restart(name)
}
/// switches a network card off and on again
pub fn restart(name: &str) -> Res<()> { let q = name.replace('\'', "''"); let mut c = cmd("powershell.exe"); c.args(["-NoProfile", "-NonInteractive", "-Command", &format!("Restart-NetAdapter -Name '{q}' -Confirm:$false")]); let (code, t) = run(c, 40_000)?; if code == 0 { Ok(()) } else { Err(first(&[t.lines().next().unwrap_or(""), "Windows could not restart the card."])) } }
/// some "optimizers" switch the receive window off, which caps every download on a line with a high ping
pub fn fix_window() -> Res<()> { if !is_admin() { return Err("This needs administrator rights.".into()); } let mut c = cmd("netsh.exe"); c.args(["int", "tcp", "set", "global", "autotuninglevel=normal"]); run(c, 8000).and_then(|r| if r.0 == 0 { Ok(()) } else { Err("Windows did not accept the change.".into()) }) }

// ---------- weak internet mode ----------
/// what Windows likes to download with
const LOUD: [&str; 4] = ["BITS", "DoSvc", "UsoSvc", "wuauserv"]; static PAUSED: Mutex<Vec<String>> = Mutex::new(vec![]);
fn weak_file() -> std::path::PathBuf { paths().data.join("weak.json") }
/// Windows' own downloads wait, and these apps stay offline. All of it ends with the mode, also after a crash
pub fn weak(pause: bool, hold: Vec<String>) -> Res<()> { if pause && is_admin() { quiet(); timer::every("weak", 60_000, || { quiet(); 60_000 }); } else { wake(); } guard::hold("weak", hold) } // Windows starts them again by itself
fn quiet() { let mut p = PAUSED.lock().unwrap(); for s in LOUD { if programs::service_runs(s) { if !p.iter().any(|x| x == s) { p.push(s.into()); let _ = write_atomic(&weak_file(), &json!({ "services": *p }).to_string()); } let _ = programs::service(s, false); } } }
fn wake() { timer::cancel("weak"); let mut p = PAUSED.lock().unwrap(); for s in p.drain(..) { if !programs::service_disabled(&s) { let _ = programs::service(&s, true); } } let _ = std::fs::remove_file(weak_file()); }
pub fn weak_stop() { if !PAUSED.lock().unwrap().is_empty() { wake(); } }
/// after a crash: what was paused goes on
pub fn weak_recover() { if let Ok(t) = std::fs::read_to_string(weak_file()) { let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null); *PAUSED.lock().unwrap() = strings(v.a("services")); if is_admin() { wake(); } } }
