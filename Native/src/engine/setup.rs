//! What V2Link brings along and where it puts itself: the engine's files, updates, start with Windows, shortcuts, links, browsers.
use super::sys::*;
use super::{core, http, tls, zip};
use crate::logic::json::*;
use crate::logic::parser::Res;
use std::path::{Path, PathBuf};
use windows::core::{Interface, GUID, PCWSTR};
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

// ---------- the engine's files ----------
#[cfg(not(debug_assertions))] static PACK: &[u8] = include_bytes!("../../assets/core.pack");
#[cfg(debug_assertions)] static PACK: &[u8] = &[];
/// Unpacks what is missing; a newer engine that was downloaded stays. For each file: length of the name, name, size, packed size, content
/// (packed with Windows' own LZMS, see build.ps1).
pub fn unpack() {
    let d = core_dir(); let mut p = PACK; if p.is_empty() { return; } let _ = std::fs::create_dir_all(&d); let n4 = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
    while p.len() > 9 { let k = p[0] as usize; let (name, size, len) = (String::from_utf8_lossy(&p[1..1 + k]).into_owned(), n4(&p[1 + k..]), n4(&p[5 + k..])); let z = &p[9 + k..9 + k + len]; p = &p[9 + k + len..]; let to = d.join(&name); if to.exists() { continue; }
        let t = d.join(format!("{name}.tmp")); match unpress(z, size) { Some(b) => if std::fs::write(&t, b).and_then(|_| std::fs::rename(&t, &to)).is_ok() { log(format!("Unpacked {name}")); }, None => log(format!("Could not unpack {name}")) } }
}
fn unpress(z: &[u8], n: usize) -> Option<Vec<u8>> {
    use std::ffi::c_void; windows::core::link!("cabinet.dll" "system" fn CreateDecompressor(kind: u32, r: *const c_void, h: *mut isize) -> i32); windows::core::link!("cabinet.dll" "system" fn Decompress(h: isize, z: *const u8, n: usize, o: *mut u8, m: usize, done: *mut usize) -> i32); windows::core::link!("cabinet.dll" "system" fn CloseDecompressor(h: isize) -> i32);
    unsafe { let mut h = 0; if CreateDecompressor(5, std::ptr::null(), &mut h) == 0 { return None; } let mut o = vec![0u8; n]; let mut done = 0; let ok = Decompress(h, z.as_ptr(), z.len(), o.as_mut_ptr(), n, &mut done) != 0 && done == n; CloseDecompressor(h); ok.then_some(o) }
}
const XRAY: &str = "https://github.com/XTLS/Xray-core/releases/latest/download/Xray-windows-64.zip";
const GEO: &str = "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/";
const WINTUN: &str = "https://www.wintun.net/builds/wintun-0.14.1.zip";
/// puts a file in the place of another one, also when that is in use
fn swap(d: &Path, name: &str, b: &[u8]) -> Res<()> { let e = |e: std::io::Error| e.to_string(); let (t, to) = (d.join(format!("{name}.new")), d.join(name)); std::fs::write(&t, b).map_err(e)?; if to.exists() && std::fs::remove_file(&to).is_err() { let old = d.join(format!("{name}.old")); let _ = std::fs::remove_file(&old); std::fs::rename(&to, &old).map_err(e)?; } std::fs::rename(&t, &to).map_err(e) }
/// what: xray | geo | wintun | all
pub fn download(what: &str, proxy: i64, news: impl Fn(&str, f64)) -> Res<()> {
    let d = core_dir(); std::fs::create_dir_all(&d).map_err(|e| e.to_string())?; let all = what == "all";
    if what == "xray" || all { if core::running() { return Err("Disconnect first to update the engine.".into()); } let z = http::download(XRAY, proxy, |p| news("Engine", p))?; for (n, b) in zip::read(&z, |n| ["xray.exe", "geoip.dat", "geosite.dat", "wintun.dll"].contains(&n) && (n == "xray.exe" || all || !d.join(n).exists()))? { swap(&d, &n, &b)?; } }
    if what == "geo" || all { for n in ["geoip.dat", "geosite.dat"] { let b = http::download(&format!("{GEO}{n}"), proxy, |p| news(n, p))?; if b.len() < 10_000 { return Err(format!("The download of {n} looks broken")); } swap(&d, n, &b)?; } }
    if what == "wintun" || all || what == "xray" && !d.join("wintun.dll").exists() { let z = http::download(WINTUN, proxy, |p| news("Wintun", p))?; let l = zip::read(&z, |n| n == "wintun/bin/amd64/wintun.dll")?; let (_, b) = l.into_iter().next().ok_or("wintun.dll is not in the archive")?; swap(&d, "wintun.dll", &b)?; } Ok(())
}

// ---------- updates from GitHub, checked by their fingerprint ----------
pub const REPO: &str = "V2R9/v2link";
pub fn newer(a: &str, b: &str) -> bool { let v = |s: &str| -> Vec<u32> { let mut l: Vec<u32> = s.trim_start_matches(['v', 'V']).split(['.', '-']).take(3).map(|x| x.parse().unwrap_or(0)).collect(); l.resize(3, 0); l }; v(a) > v(b) }
#[derive(Clone, Default)] pub struct Update { pub version: String, pub notes: String, pub page: String, pub exe: String, pub sha: String }
pub fn check(proxy: i64) -> Res<Option<Update>> {
    let r = http::ask(&format!("https://api.github.com/repos/{REPO}/releases/latest"), http::Ask { proxy, ms: 20_000, head: "Accept: application/vnd.github+json", ..Default::default() })?; if r.status != 200 { return Err(format!("GitHub answered with error {}", r.status)); } let j: Value = serde_json::from_str(&r.text()).map_err(|_| "Unexpected answer from GitHub")?; let tag = j.s("tag_name"); if !newer(tag, VERSION) { return Ok(None); }
    let asset = |n: &str| j.a("assets").iter().find(|a| a.s("name").eq_ignore_ascii_case(n)).map_or(String::new(), |a| a.s("browser_download_url").into()); Ok(Some(Update { version: tag.trim_start_matches(['v', 'V']).into(), notes: j.s("body").into(), page: j.s("html_url").into(), exe: asset("V2Link.exe"), sha: asset("V2Link.exe.sha256") }))
}
pub fn install(u: &Update, proxy: i64, news: impl FnMut(f64)) -> Res<()> {
    let own = format!("https://github.com/{REPO}/").to_lowercase(); if u.exe.is_empty() || u.sha.is_empty() { return Err("This release has no download for Windows. Get it from the releases page.".into()); } if ![&u.exe, &u.sha].iter().all(|x| x.to_lowercase().starts_with(&own)) { return Err("Unexpected download address".into()); }
    let want: String = http::get(&u.sha, proxy, 25_000)?.text().trim().chars().take_while(|c| c.is_ascii_hexdigit()).collect::<String>().to_lowercase(); if want.len() != 64 { return Err("The release's checksum file is not valid".into()); } let b = http::download(&u.exe, proxy, news)?; if tls::hex(&tls::sha256(&b)) != want { return Err("The download is damaged (its checksum is wrong). Try again.".into()); }
    // Windows lets a running program be renamed: this one moves aside, the new one takes its place
    let cur = &paths().exe; let old = old_exe(); let _ = std::fs::remove_file(&old); let no = |_| format!("V2Link can’t replace itself in {}. Download the new version from the releases page.", s(&paths().app)); let fresh = PathBuf::from(format!("{}.new", s(cur))); std::fs::write(&fresh, &b).map_err(no)?; std::fs::rename(cur, &old).map_err(no)?; if let Err(e) = std::fs::rename(&fresh, cur) { let _ = std::fs::rename(&old, cur); return Err(e.to_string()); } log("Updated; restarting"); Ok(())
}
fn old_exe() -> PathBuf { PathBuf::from(format!("{}.old", s(&paths().exe))) }
/// the version before could not be deleted while it was running
pub fn tidy() { let _ = std::fs::remove_file(old_exe()); }

// ---------- start with Windows ----------
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const TASK: &str = "V2Link Desktop";
fn tasks(args: &[&str]) -> bool { let mut c = cmd("schtasks.exe"); c.args(args); run(c, 10_000).map_or(false, |r| r.0 == 0) }
/// "" | "user" | "admin"
pub fn autostart() -> &'static str { if reg_text(HKCU, RUN, "V2Link").is_some() { "user" } else if tasks(&["/Query", "/TN", TASK]) { "admin" } else { "" } }
pub fn set_autostart(on: bool, admin: bool) -> Res<()> {
    if paths().alone { return Ok(()); } let exe = s(&paths().exe); if on && !admin { reg_set_text(HKCU, RUN, "V2Link", &format!("\"{exe}\" --minimized"))?; } else { reg_del(HKCU, RUN, "V2Link"); } if is_admin() { tasks(&["/Delete", "/TN", TASK, "/F"]); }
    if on && admin { if !is_admin() { return Err("Restart V2Link as administrator to start it with those rights.".into()); } if !tasks(&["/Create", "/TN", TASK, "/TR", &format!("\\\"{exe}\\\" --minimized"), "/SC", "ONLOGON", "/RL", "HIGHEST", "/F", "/DELAY", "0000:10"]) { return Err("Could not create the startup task.".into()); } } Ok(())
}
/// the entry points at the place where V2Link is now, also after it was moved
pub fn follow_autostart() { if paths().alone { return; } if let Some(v) = reg_text(HKCU, RUN, "V2Link") { let want = format!("\"{}\" --minimized", s(&paths().exe)); if v != want { let _ = reg_set_text(HKCU, RUN, "V2Link", &want); } } }

// ---------- shortcuts ----------
pub fn folder(id: &GUID) -> Option<PathBuf> { unsafe { let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?; let t = p.to_string().ok(); CoTaskMemFree(Some(p.0 as *const _)); t.map(PathBuf::from) } }
fn desktop() -> Option<PathBuf> { folder(&FOLDERID_Desktop).map(|d| d.join("V2Link.lnk")) }
fn make_link(at: &Path) -> windows::core::Result<()> { unsafe { let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?; let (e, d, t) = (wide(&s(&paths().exe)), wide(&s(&paths().app)), wide("V2Link: use your own V2Ray, Xray and Outline servers")); l.SetPath(PCWSTR(e.as_ptr()))?; l.SetWorkingDirectory(PCWSTR(d.as_ptr()))?; l.SetIconLocation(PCWSTR(e.as_ptr()), 0)?; l.SetDescription(PCWSTR(t.as_ptr()))?; let f: IPersistFile = l.cast()?; let w = wide(&s(at)); f.Save(PCWSTR(w.as_ptr()), true) } }
/// where a shortcut goes
pub fn link_target(p: &str) -> Option<String> { com(|| link_goes_to(Path::new(p))) }
fn link_goes_to(at: &Path) -> Option<String> { unsafe { let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?; let f: IPersistFile = l.cast().ok()?; let w = wide(&s(at)); f.Load(PCWSTR(w.as_ptr()), STGM_READ).ok()?; let mut b = [0u16; 1024]; l.GetPath(&mut b, &mut WIN32_FIND_DATAW::default(), 0).ok()?; Some(from_wide(&b)) } }
pub fn has_desktop() -> bool { desktop().map_or(false, |d| d.exists()) }
pub fn set_desktop(on: bool) -> Res<()> { if paths().alone { return Ok(()); } let d = desktop().ok_or("The desktop folder was not found")?; if on { com(|| make_link(&d)).map_err(|e| e.message()) } else if d.exists() { std::fs::remove_file(&d).map_err(|e| e.to_string()) } else { Ok(()) } }
/// the entry in the Start menu, and those on the desktop and the taskbar if there are any, lead to this file
pub fn follow_shortcuts() { if paths().alone { return; } com(|| { let exe = s(&paths().exe); for (p, make) in [(folder(&FOLDERID_Programs).map(|d| d.join("V2Link.lnk")), true), (desktop(), false), (folder(&FOLDERID_RoamingAppData).map(|d| d.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\V2Link.lnk")), false)] { if let Some(p) = p { if (make || p.exists()) && !link_goes_to(&p).map_or(false, |t| t.eq_ignore_ascii_case(&exe)) { let _ = make_link(&p); } } } }) }
/// runs something that needs COM on this thread
pub fn com<T>(f: impl FnOnce() -> T) -> T { unsafe { let ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok(); let r = f(); if ok { CoUninitialize(); } r } }

// ---------- links: vless://… opens V2Link ----------
pub const OWN: [&str; 3] = ["v2link", "v2lan", "v2net"];
pub const SERVERS: [&str; 7] = ["vless", "vmess", "trojan", "ss", "ssconf", "hysteria2", "hy2"];
pub fn link_of(args: &[String]) -> Option<String> { args.iter().find(|a| a.split_once("://").map_or(false, |(s, _)| { let s = s.to_lowercase(); OWN.contains(&s.as_str()) || SERVERS.contains(&s.as_str()) })).cloned() }
fn command() -> String { format!("\"{}\" \"%1\"", s(&paths().exe)) }
pub fn opens(scheme: &str) -> bool { reg_text(HKCU, &format!(r"Software\Classes\{scheme}\shell\open\command"), "").map_or(false, |c| c.eq_ignore_ascii_case(&command())) }
pub fn set_links(l: &[&str], on: bool) { if paths().alone { return; } for x in l { let k = format!(r"Software\Classes\{x}"); if on { let _ = reg_set_text(HKCU, &k, "", &format!("URL:{x} link (V2Link)")); let _ = reg_set_text(HKCU, &k, "URL Protocol", ""); let _ = reg_set_text(HKCU, &format!(r"{k}\DefaultIcon"), "", &format!("\"{}\",0", s(&paths().exe))); let _ = reg_set_text(HKCU, &format!(r"{k}\shell\open\command"), "", &command()); } else if opens(x) { reg_del_tree(HKCU, &k); } } }

// ---------- V2Link for Chrome: the browsers may start this program ----------
const HOST: &str = "com.v2chrome.host"; // older installations use this name
const BROWSERS: [&str; 6] = [r"Software\Google\Chrome", r"Software\Microsoft\Edge", r"Software\BraveSoftware\Brave-Browser", r"Software\Chromium", r"Software\Vivaldi", r"Software\Yandex\YandexBrowser"];
fn manifest() -> PathBuf { paths().data.join("browser-host.json") }
fn host_key(b: &str) -> String { format!(r"{b}\NativeMessagingHosts\{HOST}") }
fn ours(b: &str) -> bool { reg_text(HKCU, &host_key(b), "").map_or(false, |v| v.eq_ignore_ascii_case(&s(&manifest()))) }
pub fn browsers() -> bool { ours(BROWSERS[0]) && manifest().exists() }
pub fn set_browsers(on: bool) {
    if paths().alone { return; } if on { let m = json!({ "name": HOST, "description": "V2Link for Windows", "path": s(&paths().exe), "type": "stdio", "allowed_origins": ["chrome-extension://hmlmoegjpjafonephabhgnhdgphmlhkp/", "chrome-extension://glokocacbockfeekejjpgidpabbnpmkl/"] }); let _ = std::fs::write(manifest(), m.to_string()); }
    for b in BROWSERS { if on { let _ = reg_set_text(HKCU, &host_key(b), "", &s(&manifest())); } else if ours(b) { reg_del_tree(HKCU, &host_key(b)); } } if !on { let _ = std::fs::remove_file(manifest()); }
}
