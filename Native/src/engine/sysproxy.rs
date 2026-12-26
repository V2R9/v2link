//! Windows' proxy setting, which browsers and most programs follow. What was set before is written to disk first, so it comes
//! back even after a crash.
use super::sys::*;
use crate::logic::json::*;
use std::ffi::c_void;
use std::sync::Mutex;
use windows::Win32::Networking::WinInet::*;

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
static L: Mutex<()> = Mutex::new(());
fn file() -> std::path::PathBuf { paths().data.join("proxy-backup.json") }
pub fn active() -> bool { file().exists() }
pub fn set(server: &str, bypass: &str) {
    if paths().alone { return; } let _g = L.lock(); if !file().exists() { let mut c = read(); if c.s("server") == server { c.put("ours", true); } let _ = write_atomic(&file(), &c.to_string()); }
    apply(1 | 2, server, if bypass.trim().is_empty() { "<local>" } else { bypass }, ""); log(format!("System proxy set to {server}"));
}
pub fn restore() {
    let _g = L.lock(); let Ok(t) = std::fs::read_to_string(file()) else { return }; let b: Value = serde_json::from_str(&t).unwrap_or(Value::Null); let mut f = 1; if b.b("enabled") && !b.b("ours") { f |= 2; } if b.b("pac") { f |= 4; } if b.b("autoDetect") { f |= 8; }
    apply(f, b.s("server"), b.s("bypass"), b.s("pac")); let _ = std::fs::remove_file(file()); log("System proxy restored");
}
/// something was left over: V2Link didn’t end properly last time
pub fn recover() { if !paths().alone && active() { log("Recovering system proxy after an unclean exit"); restore(); } }
pub fn read() -> Value {
    let t = |n: &str| reg_text(HKCU, KEY, n).unwrap_or_default(); let auto = reg_bytes(HKCU, &format!(r"{KEY}\Connections"), "DefaultConnectionSettings").map_or(false, |b| b.len() > 8 && b[8] & 8 != 0);
    json!({ "enabled": reg_num(HKCU, KEY, "ProxyEnable") == Some(1), "server": t("ProxyServer"), "bypass": t("ProxyOverride"), "pac": t("AutoConfigURL"), "autoDetect": auto })
}
fn apply(flags: u32, server: &str, bypass: &str, pac: &str) {
    unsafe {
        let (mut a, mut b, mut c) = (wide(server), wide(bypass), wide(pac)); let opt = |id: INTERNET_PER_CONN, v: INTERNET_PER_CONN_OPTIONW_0| INTERNET_PER_CONN_OPTIONW { dwOption: id, Value: v }; let text = |p: &mut Vec<u16>| INTERNET_PER_CONN_OPTIONW_0 { pszValue: windows::core::PWSTR(p.as_mut_ptr()) };
        let mut o = vec![opt(INTERNET_PER_CONN_FLAGS, INTERNET_PER_CONN_OPTIONW_0 { dwValue: flags }), opt(INTERNET_PER_CONN_PROXY_SERVER, text(&mut a)), opt(INTERNET_PER_CONN_PROXY_BYPASS, text(&mut b))]; if !pac.is_empty() { o.push(opt(INTERNET_PER_CONN_AUTOCONFIG_URL, text(&mut c))); }
        let l = INTERNET_PER_CONN_OPTION_LISTW { dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32, pszConnection: windows::core::PWSTR::null(), dwOptionCount: o.len() as u32, dwOptionError: 0, pOptions: o.as_mut_ptr() };
        if InternetSetOptionW(None, INTERNET_OPTION_PER_CONNECTION_OPTION, Some(&l as *const _ as *const c_void), l.dwSize).is_err() { log("InternetSetOption failed"); }
        // some programs read these directly
        let _ = reg_set_num(HKCU, KEY, "ProxyEnable", (flags & 2 != 0) as u32); let _ = reg_set_text(HKCU, KEY, "ProxyServer", server); let _ = reg_set_text(HKCU, KEY, "ProxyOverride", bypass); if pac.is_empty() { reg_del(HKCU, KEY, "AutoConfigURL"); } else { let _ = reg_set_text(HKCU, KEY, "AutoConfigURL", pac); }
        for x in [INTERNET_OPTION_PROXY_SETTINGS_CHANGED, INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH] { let _ = InternetSetOptionW(None, x, None, 0); }
    }
}
