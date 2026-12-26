//! Performance: Windows settings that use the network, the CPU or a game's smoothness. The value that was there before is saved first
//! (tweaks.json), so every change can be undone exactly. And the power plans, and the programs that start with Windows.
use super::sys::*;
use super::{links, programs, setup};
use crate::logic::common::now;
use crate::logic::json::*;
use crate::logic::parser::Res;
use crate::logic::text::file_name;
use std::sync::Mutex;
use windows::core::GUID;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// ---------- registry values, by "HKLM\…" ----------
fn root(p: &str) -> (windows::Win32::System::Registry::HKEY, &str) { (if p.starts_with("HKLM") { HKLM } else { HKCU }, &p[5..]) }
pub fn read(p: &str, n: &str) -> Value { let (r, k) = root(p); if let Some(v) = reg_num(r, k, n) { return (v as i32).into(); } reg_text(r, k, n).map_or(Value::Null, Value::from) }
fn write(p: &str, n: &str, v: &Value) -> Res<()> { let (r, k) = root(p); match v { Value::Null => { reg_del(r, k, n); Ok(()) } Value::Number(x) => reg_set_num(r, k, n, x.as_i64().unwrap_or(0) as u32), v => reg_set_text(r, k, n, &say(v)) } }
/// Windows also protects the user's own "Policies" branch
fn guarded(p: &str) -> bool { p.starts_with("HKLM") || p.starts_with(r"HKCU\Software\Policies") }
/// policy keys that were made only for our values and are empty now go too
fn tidy(p: &str) { let mut p = p.to_string(); loop { let l = p.to_lowercase(); let Some(i) = l.find(r"\policies\microsoft\") else { return }; let r = &l[i + 20..]; if r == "windows" || r.is_empty() || r.contains('\\') && !r.starts_with(r"windows\") { return; } let (h, k) = root(&p); let (a, b) = reg_names(h, k); if !a.is_empty() || !b.is_empty() { return; } reg_del_tree(h, k); let Some(j) = p.rfind('\\') else { return }; p.truncate(j); } }

// ---------- the settings ----------
struct Tw { id: &'static str, after: &'static str, good: bool, /** path, name, on, what Windows does without a value ("" = nothing) */ regs: &'static [(&'static str, &'static str, &'static str, &'static str)], svc: &'static [&'static str] }
const CDM: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager"; const MM: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile"; const MOUSE: &str = r"HKCU\Control Panel\Mouse"; const AU: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU"; const UX: &str = r"HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings"; const GFX: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const ALL: [Tw; 15] = [
    Tw { id: "recording", after: "", good: true, regs: &[(r"HKCU\System\GameConfigStore", "GameDVR_Enabled", "0", "1"), (r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", "0", "1")], svc: &[] },
    Tw { id: "gamemode", after: "", good: true, regs: &[(r"HKCU\Software\Microsoft\GameBar", "AutoGameModeEnabled", "1", "1")], svc: &[] },
    Tw { id: "gpu", after: "restart", good: false, regs: &[(GFX, "HwSchMode", "2", "")], svc: &[] },
    Tw { id: "mouse", after: "", good: false, regs: &[(MOUSE, "MouseSpeed", "'0", "'1"), (MOUSE, "MouseThreshold1", "'0", "'6"), (MOUSE, "MouseThreshold2", "'0", "'10")], svc: &[] },
    Tw { id: "throttle", after: "restart", good: false, regs: &[(MM, "NetworkThrottlingIndex", "-1", "10"), (MM, "SystemResponsiveness", "10", "20")], svc: &[] },
    Tw { id: "tcpack", after: "restart", good: false, regs: &[], svc: &[] },
    Tw { id: "effects", after: "", good: false, regs: &[(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency", "0", "1")], svc: &[] },
    Tw { id: "delivery", after: "", good: true, regs: &[(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", "0", "")], svc: &[] },
    Tw { id: "background", after: "signout", good: false, regs: &[(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", "LetAppsRunInBackground", "2", "")], svc: &[] },
    Tw { id: "telemetry", after: "", good: false, regs: &[(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", "1", "")], svc: &["DiagTrack"] },
    Tw { id: "ads", after: "", good: true, regs: &[(r"HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", "0", "1"), (CDM, "SilentInstalledAppsEnabled", "0", "1"), (CDM, "SystemPaneSuggestionsEnabled", "0", "1"), (CDM, "SoftLandingEnabled", "0", "1"), (CDM, "SubscribedContent-338388Enabled", "0", "1"), (CDM, "SubscribedContent-338389Enabled", "0", "1"), (CDM, "SubscribedContent-353694Enabled", "0", "1"), (CDM, "SubscribedContent-353696Enabled", "0", "1")], svc: &[] },
    Tw { id: "websearch", after: "signout", good: false, regs: &[(r"HKCU\Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", "1", "")], svc: &[] },
    Tw { id: "widgets", after: "signout", good: false, regs: &[(r"HKLM\SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", "0", "")], svc: &[] },
    Tw { id: "store", after: "", good: false, regs: &[(r"HKLM\SOFTWARE\Policies\Microsoft\WindowsStore", "AutoDownload", "2", "")], svc: &[] },
    Tw { id: "drivers", after: "", good: false, regs: &[(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate", "ExcludeWUDriversInQualityUpdate", "1", "")], svc: &[] },
];
/// "'0" is a text, "0" a number
fn val(s: &str) -> Value { if s.is_empty() { Value::Null } else if let Some(t) = s.strip_prefix('\'') { t.into() } else { s.parse::<i64>().unwrap_or(0).into() } }
type Reg = (String, String, Value, Value);
fn regs(t: &Tw) -> Vec<Reg> { if t.id != "tcpack" { return t.regs.iter().map(|r| (r.0.into(), r.1.into(), val(r.2), val(r.3))).collect(); } links::cards().into_iter().filter(|c| c.up && (c.kind == 6 || c.kind == 71) && !c.desc.to_lowercase().contains("virtual")).flat_map(|c| ["TcpAckFrequency", "TCPNoDelay"].map(|n| (format!(r"HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{}", c.id), n.to_string(), Value::from(1), Value::Null))).collect() }
fn needs_admin(t: &Tw) -> bool { t.id == "tcpack" || !t.svc.is_empty() || t.regs.iter().any(|r| guarded(r.0)) }
fn is_on(t: &Tw) -> bool { let r = regs(t); !r.is_empty() && r.iter().all(|(p, n, on, def)| { let v = read(p, n); let v = if v.is_null() { def.clone() } else { v }; !v.is_null() && say(&v) == say(on) }) && t.svc.iter().all(|s| matches!(programs::service_start(s), None | Some(4))) }

// ---------- saved values ----------
static L: Mutex<()> = Mutex::new(()); fn file() -> std::path::PathBuf { paths().data.join("tweaks.json") }
fn saved() -> Value { std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()).filter(|v: &Value| v.is_object()).unwrap_or(json!({})) }
fn keep(v: &Value) -> Res<()> { write_atomic(&file(), &v.to_string()) }
/// remembers the present value (only the first time, so a second change can’t overwrite the original)
fn save_old(b: &mut Value, id: &str, p: &str, n: &str) { let m = b.as_object_mut().unwrap().entry(id).or_insert(json!({})); let k = format!("{p}|{n}"); if m.get(&k).is_none() { m.as_object_mut().unwrap().insert(k, read(p, n)); } }
fn save_svc(b: &mut Value, id: &str, s: &str) { let m = b.as_object_mut().unwrap().entry(id).or_insert(json!({})); let k = format!("svc|{s}"); if m.get(&k).is_none() { m.as_object_mut().unwrap().insert(k, programs::service_start(s).map_or(-1, |v| v as i64).into()); } }
fn restore(id: &str) -> Res<()> { let mut b = saved(); let Some(m) = b.as_object_mut().unwrap().shift_remove(id) else { return Ok(()) }; if let Some(m) = m.as_object() { for (k, v) in m { if let Some(s) = k.strip_prefix("svc|") { set_start(s, number(v).unwrap_or(-1.0) as i64); continue; } let Some((p, n)) = k.rsplit_once('|') else { continue }; write(p, n, v)?; if v.is_null() { tidy(p); } } } keep(&b) }
/// 2 by itself, 3 when needed, 4 never
fn set_start(s: &str, v: i64) { if !(2..=4).contains(&v) || programs::service_start(s).is_none() { return; } if !tool("sc.exe", &["config", s, "start=", match v { 2 => "auto", 3 => "demand", _ => "disabled" }], 20_000) { if let Err(e) = reg_set_num(HKLM, &format!(r"SYSTEM\CurrentControlSet\Services\{s}"), "Start", v as u32) { log(format!("Service {s}: {e}")); } } } // some of Windows' own services refuse "sc config"; the registry value counts from the next start
pub fn tool(exe: &str, a: &[&str], ms: u32) -> bool { let mut c = cmd(exe); c.args(a); run(c, ms).map_or(false, |r| r.0 == 0) }

#[derive(Clone, Default)] pub struct Item { pub id: &'static str, pub on: bool, pub admin: bool, pub after: &'static str, pub good: bool, pub works: bool }
#[derive(Clone, Default)] pub struct State { pub items: Vec<Item>, /** normal, notify, pause, off */ pub update: &'static str, pub until: String, /** Windows switched its update service on again */ pub woke: bool, pub plans: Vec<(String, String, bool)>, pub changed: bool }
pub fn get() -> State { let (update, until, woke) = update(); State { items: ALL.iter().map(|t| Item { id: t.id, on: is_on(t), admin: needs_admin(t), after: t.after, good: t.good, works: t.id != "gpu" || !read(GFX, "HwSchMode").is_null() }).collect(), update, until, woke, plans: plans(), changed: saved().as_object().map_or(false, |m| !m.is_empty()) } }
const ADMIN: &str = "This setting needs administrator rights. Use “Restart as administrator”.";
pub fn set(id: &str, on: bool) -> Res<()> {
    let _g = L.lock().unwrap_or_else(|e| e.into_inner()); let t = ALL.iter().find(|t| t.id == id).ok_or("Unknown setting")?; if needs_admin(t) && !is_admin() { return Err(ADMIN.into()); } let r = regs(t);
    if on { let mut b = saved(); for (p, n, ..) in &r { save_old(&mut b, id, p, n); } for s in t.svc { save_svc(&mut b, id, s); } keep(&b)?; for (p, n, v, _) in &r { if let Err(e) = write(p, n, v) { let _ = restore(id); return Err(format!("Windows refused this change: {e}")); } } for s in t.svc { set_start(s, 4); let _ = programs::service(s, false); } } // the old values are on disk before anything changes
    else { let mine = saved().get(id).is_some(); if mine { restore(id)?; } if !mine || is_on(t) { for (p, n, _, d) in &r { write(p, n, d)?; } } for s in t.svc { if programs::service_start(s) == Some(4) { set_start(s, 2); } if programs::service_start(s) == Some(2) { let _ = programs::service(s, true); } } } // it was already on before V2Link: "off" then means Windows' own default
    applied(id); log(format!("Performance: {id} {}", if on { "on" } else { "off" })); Ok(())
}
/// makes a change visible without signing out
fn applied(id: &str) { unsafe { if id == "mouse" { let i = |n: &str, d: i32| say(&read(MOUSE, n)).parse().unwrap_or(d); let mut v = [i("MouseThreshold1", 6), i("MouseThreshold2", 10), i("MouseSpeed", 1)]; let _ = SystemParametersInfoW(SPI_SETMOUSE, 0, Some(v.as_mut_ptr() as *mut _), SPIF_SENDCHANGE); } if id == "effects" { let w = wide("ImmersiveColorSet"); SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w.as_ptr() as isize), SMTO_ABORTIFHUNG, 1000, None); } } }
/// the safe set: nothing here switches off updates or security
pub fn recommended() -> Res<()> { for t in ALL.iter().filter(|t| t.good) { if is_on(t) || needs_admin(t) && !is_admin() { continue; } set(t.id, true)?; } Ok(()) }
/// puts every value V2Link changed back to what it was
pub fn undo_all() -> Res<()> { let _g = L.lock().unwrap_or_else(|e| e.into_inner()); let b = saved(); let m = b.as_object().unwrap(); if !is_admin() && m.values().filter_map(|v| v.as_object()).any(|v| v.keys().any(|k| guarded(k) || k.starts_with("svc|"))) { return Err("Some of these settings need administrator rights. Use “Restart as administrator”.".into()); } for id in m.keys() { restore(id)?; applied(id); if let Some(t) = ALL.iter().find(|t| t.id == id) { for s in t.svc { if programs::service_start(s) == Some(2) { let _ = programs::service(s, true); } } } } log("Performance: everything undone"); Ok(()) }

// ---------- Windows Update ----------
const UPD: [&str; 3] = ["wuauserv", "UsoSvc", "WaaSMedicSvc"]; const PAUSE: [&str; 6] = ["PauseUpdatesStartTime", "PauseUpdatesExpiryTime", "PauseFeatureUpdatesStartTime", "PauseFeatureUpdatesEndTime", "PauseQualityUpdatesStartTime", "PauseQualityUpdatesEndTime"];
/// a moment as "2026-12-26T14:00:00Z"
fn iso(ms: i64) -> String { let s = ms / 1000; let (d, t) = (s.div_euclid(86400), s.rem_euclid(86400)); let z = d + 719468; let era = z.div_euclid(146097); let doe = z.rem_euclid(146097); let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153; let (dd, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 }); format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", yoe + era * 400 + (m <= 2) as i64, m, dd, t / 3600, t % 3600 / 60, t % 60) }
fn paused() -> Option<String> { let v = say(&read(UX, "PauseUpdatesExpiryTime")); (v.len() >= 19 && v.as_str() > iso(now()).as_str()).then_some(v) } // written the same way, so the later one is the greater one
fn update() -> (&'static str, String, bool) { let n = |k: &str| number(&read(AU, k)).unwrap_or(0.0) as i64; let start = programs::service_start("wuauserv"); let until = paused(); let no = n("NoAutoUpdate") == 1; let mode = if no || start == Some(4) { "off" } else if until.is_some() { "pause" } else if n("AUOptions") == 2 { "notify" } else { "normal" }; (mode, until.map_or(String::new(), |u| u[..10].to_string()), no && saved().get("update").is_some() && start != Some(4)) }
pub fn set_update(mode: &str, days: i64) -> Res<()> {
    if !is_admin() { return Err("Windows Update settings need administrator rights. Use “Restart as administrator”.".into()); } let _g = L.lock().unwrap_or_else(|e| e.into_inner()); restore("update")?; let null = Value::Null;
    if mode == "normal" { write(AU, "NoAutoUpdate", &null)?; write(AU, "AUOptions", &null)?; if paused().is_some() { for n in PAUSE { write(UX, n, &null)?; } } for (s, v) in [("wuauserv", 3), ("UsoSvc", 2), ("WaaSMedicSvc", 3)] { if programs::service_start(s) == Some(4) { set_start(s, v); } } let _ = programs::service("UsoSvc", true); } // also clears a block that was made outside V2Link
    else { let mut b = saved(); for n in ["NoAutoUpdate", "AUOptions"] { save_old(&mut b, "update", AU, n); } for n in PAUSE { save_old(&mut b, "update", UX, n); } for s in UPD { save_svc(&mut b, "update", s); } keep(&b)?; match mode { "notify" => { write(AU, "NoAutoUpdate", &0.into())?; write(AU, "AUOptions", &2.into())?; } "pause" => { let (a, z) = (iso(now()), iso(now() + days.clamp(1, 3650) * 86_400_000)); for n in PAUSE { write(UX, n, &if n.ends_with("StartTime") { a.clone() } else { z.clone() }.into())?; } } _ => { write(AU, "NoAutoUpdate", &1.into())?; for s in UPD { set_start(s, 4); let _ = programs::service(s, false); } } } } log(format!("Performance: Windows Update {mode}")); Ok(())
}
/// at start: Windows sometimes switches its update service on again; "off" stays as it was chosen
pub fn reapply() { if !is_admin() || saved().get("update").is_none() || number(&read(AU, "NoAutoUpdate")) != Some(1.0) { return; } for s in UPD { if programs::service_start(s).map_or(false, |v| v != 4) { set_start(s, 4); let _ = programs::service(s, false); log(format!("Performance: {s} was switched back on by Windows; off again")); } } }

// ---------- power plans ----------
windows::core::link!("powrprof.dll" "system" fn PowerGetActiveScheme(root: isize, scheme: *mut *mut GUID) -> u32);
windows::core::link!("powrprof.dll" "system" fn PowerSetActiveScheme(root: isize, scheme: *const GUID) -> u32);
windows::core::link!("powrprof.dll" "system" fn PowerEnumerate(root: isize, scheme: *const GUID, sub: *const GUID, access: u32, index: u32, buf: *mut u8, size: *mut u32) -> u32);
windows::core::link!("powrprof.dll" "system" fn PowerReadFriendlyName(root: isize, scheme: *const GUID, sub: *const GUID, setting: *const GUID, buf: *mut u8, size: *mut u32) -> u32);
fn active() -> Option<GUID> { unsafe { let mut p = std::ptr::null_mut(); if PowerGetActiveScheme(0, &mut p) != 0 || p.is_null() { return None; } let g = *p; let _ = LocalFree(Some(HLOCAL(p as *mut _))); Some(g) } }
fn schemes() -> Vec<(GUID, String)> { let mut l = vec![]; for i in 0..64 { unsafe { let mut g = GUID::zeroed(); let mut n = 16; if PowerEnumerate(0, std::ptr::null(), std::ptr::null(), 16, i, &mut g as *mut _ as *mut u8, &mut n) != 0 { break; } let mut b = [0u16; 512]; let mut n = 1024; let name = if PowerReadFriendlyName(0, &g, std::ptr::null(), std::ptr::null(), b.as_mut_ptr() as *mut u8, &mut n) == 0 { from_wide(&b) } else { String::new() }; l.push((g, name)); } } l }
fn text(g: &GUID) -> String { format!("{g:?}").to_lowercase() }
fn plans() -> Vec<(String, String, bool)> { let a = active(); schemes().into_iter().map(|(g, n)| (text(&g), n, Some(g) == a)).collect() }
pub fn plan() -> String { active().map_or(String::new(), |g| text(&g)) }
pub fn set_plan(id: &str) -> bool { schemes().into_iter().find(|x| text(&x.0) == id.to_lowercase()).map_or(false, |x| unsafe { PowerSetActiveScheme(0, &x.0) } == 0) }
/// the fastest plan this PC has
pub fn fastest() -> Option<String> { let l = schemes(); l.iter().find(|(g, n)| n.to_lowercase().contains("ultimate") || text(g) == "e9a42b02-d5df-448d-aa00-03f14749eb61").or_else(|| l.iter().find(|x| text(&x.0) == "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c")).map(|x| text(&x.0)) }

// ---------- repair ----------
pub fn repair(what: &str) -> Res<()> {
    let need = || if is_admin() { Ok(()) } else { Err("This repair needs administrator rights. Use “Restart as administrator”.".to_string()) }; match what { "dns" => { super::dns::flush(); Ok(()) } "ip" => { tool("ipconfig.exe", &["/renew"], 60_000); Ok(()) } "winsock" => { need()?; if tool("netsh.exe", &["winsock", "reset"], 20_000) { Ok(()) } else { Err("Windows refused the reset.".into()) } } "tcpip" => { need()?; for a in [["int", "ip", "reset"], ["int", "ipv6", "reset"], ["int", "tcp", "reset"]] { tool("netsh.exe", &a, 20_000); } Ok(()) }
        _ => { need()?; let i = links::main_index(); let n = links::cards().into_iter().find(|c| c.index == i && i != 0).ok_or("No active network card found.")?.name; super::card::restart(&n) } }
}

// ---------- programs that start with Windows, switched the same way Task Manager does it (nothing is deleted) ----------
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run"; const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run"; const OK: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
#[derive(Clone, Default)] pub struct Start { pub scope: &'static str, pub name: String, pub path: String, pub cmd: String, pub title: String, pub on: bool, pub admin: bool, pub missing: bool }
fn approved(s: &str) -> (windows::Win32::System::Registry::HKEY, String) { (if s.starts_with('m') { HKLM } else { HKCU }, format!(r"{OK}\{}", if s.ends_with("dir") { "StartupFolder" } else if s.ends_with("32") { "Run32" } else { "Run" })) }
pub fn startup() -> Vec<Start> {
    let mut l: Vec<Start> = vec![]; let mut add = |scope: &'static str, name: String, cmd: String| { let exe = exe_of(&cmd); if exe.as_ref().map_or(false, |e| e.eq_ignore_ascii_case(&s(&paths().exe))) { return; } let (h, k) = approved(scope); let on = !reg_bytes(h, &k, &name).map_or(false, |b| b.first().map_or(false, |x| x & 1 == 1)); let there = exe.as_ref().map_or(false, |e| std::path::Path::new(e).exists()); let title = if there { programs::name(exe.as_ref().unwrap()) } else { programs::stem(&name).trim_end_matches(".lnk").to_string() }; l.push(Start { scope, on, admin: scope.starts_with('m'), missing: exe.is_some() && !there, path: exe.unwrap_or_default(), title, name, cmd }); }; // V2Link has its own switch
    for (scope, h, k) in [("u-run", HKCU, RUN), ("m-run", HKLM, RUN), ("m-run32", HKLM, RUN32)] { for (n, v) in reg_values(h, k) { if !n.is_empty() { add(scope, n, programs::expand(&v)); } } } for (scope, id) in [("u-dir", &windows::Win32::UI::Shell::FOLDERID_Startup), ("m-dir", &windows::Win32::UI::Shell::FOLDERID_CommonStartup)] { if let Some(d) = setup::folder(id) { if let Ok(r) = std::fs::read_dir(d) { for e in r.flatten() { let n = e.file_name().to_string_lossy().into_owned(); if !n.eq_ignore_ascii_case("desktop.ini") { add(scope, n, s(&e.path())); } } } } } l
}
/// the program inside a start command, or behind a shortcut
fn exe_of(c: &str) -> Option<String> { let c = c.trim(); if c.to_lowercase().ends_with(".lnk") { return Some(setup::link_target(c).filter(|t| !t.is_empty()).unwrap_or(c.into())); } if let Some(r) = c.strip_prefix('"') { return r.split('"').next().filter(|x| !x.is_empty()).map(String::from); } match c.to_lowercase().find(".exe") { Some(i) if i > 0 => Some(c[..i + 4].into()), _ => std::path::Path::new(c).exists().then(|| c.into()) } }
pub fn set_startup(scope: &str, name: &str, on: bool) -> Res<()> { let (h, k) = approved(scope); if scope.starts_with('m') && !is_admin() { return Err("This program starts for every user of the PC: changing it needs administrator rights.".into()); } let mut b = vec![0u8; 12]; b[0] = if on { 2 } else { 3 }; if !on { b[4..12].copy_from_slice(&(((now() + 11_644_473_600_000) as u64) * 10_000).to_le_bytes()); } reg_set_bytes(h, &k, name, &b) }
#[allow(dead_code)] fn _f() -> &'static str { file_name("") }
