//! Programs the way people know them. Windows runs its services behind one program (svchost.exe), so those are told apart by their
//! service: "C:\…\svchost.exe|DoSvc". And programs that get a new folder with every update are found again in the one they have now.
use super::sys::*;
use crate::logic::parser::Res;
use crate::logic::text::file_name;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Services::*;
use windows::Win32::Foundation::CloseHandle;

pub fn path_of(key: &str) -> &str { key.split('|').next().unwrap() }
pub fn service_of(key: &str) -> &str { key.split_once('|').map_or("", |x| x.1) }
/// V2Link and its engines: they only carry what the others use
pub fn is_own(path: &str) -> bool { let f = file_name(path).to_lowercase(); path.contains('\\') && (f == "xray.exe" || f == "xray-test.exe" || f.starts_with("v2link") && f.ends_with(".exe")) }

// ---------- services ----------
#[derive(Default)] struct Svc { by: HashMap<u32, Vec<(String, String)>>, titles: HashMap<String, String>, at: Option<Instant>, plain: HashMap<u32, Instant> }
static S: Mutex<Option<Svc>> = Mutex::new(None);
/// one per signed-in user has a number at its end that changes
fn no_number(s: &str) -> String { match s.rsplit_once('_') { Some((a, b)) if b.len() >= 3 && b.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) => a.into(), _ => s.into() } }
fn read(s: &mut Svc) {
    unsafe {
        s.at = Some(Instant::now()); let Ok(m) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) else { return }; let mut resume = 0u32; let mut by: HashMap<u32, Vec<(String, String)>> = HashMap::new(); let mut b = vec![0u64; 1 << 15];
        loop {
            let (mut need, mut n) = (0u32, 0u32); let sl = std::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, b.len() * 8); let r = EnumServicesStatusExW(m, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, Some(sl), &mut need, &mut n, Some(&mut resume), PCWSTR::null()); let more = r.is_err() && need > 0;
            for e in std::slice::from_raw_parts(b.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, n as usize) { let (mut a, mut t) = (e.lpServiceName.to_string().unwrap_or_default(), e.lpDisplayName.to_string().unwrap_or_default()); if e.ServiceStatusProcess.dwServiceType.0 & 0x40 != 0 { a = no_number(&a); t = no_number(&t); } s.titles.insert(a.to_lowercase(), t.clone()); let p = e.ServiceStatusProcess.dwProcessId; if p > 0 { by.entry(p).or_default().push((a, t)); } }
            if !more || n == 0 { break; }
        }
        let _ = CloseServiceHandle(m); s.by = by;
    }
}
fn with<T>(f: impl FnOnce(&mut Svc) -> T) -> T { f(S.lock().unwrap().get_or_insert_default()) }
fn fresh(s: &mut Svc, secs: u64) { if s.at.map_or(true, |t| t.elapsed() > Duration::from_secs(secs)) { read(s); } }
/// the Windows services inside a process (name, title); none for an ordinary program
pub fn services(pid: u32) -> Vec<(String, String)> {
    with(|s| { fresh(s, 90); if let Some(l) = s.by.get(&pid) { return l.clone(); } if s.plain.get(&pid).map_or(false, |t| t.elapsed().as_secs() < 60) { return vec![]; } fresh(s, 3); if let Some(l) = s.by.get(&pid) { return l.clone(); } if s.plain.len() > 4000 { s.plain.clear(); } s.plain.insert(pid, Instant::now()); vec![] }) // it may have started a moment ago; that is looked up once
}
/// the program of a service, for a process whose own path Windows only shows to an administrator
pub fn image_of(pid: u32) -> Option<String> {
    let l = services(pid); let n = &l.first()?.0; let v = reg_text(HKLM, &format!(r"SYSTEM\CurrentControlSet\Services\{n}"), "ImagePath")?; let v = expand(v.trim()); let v = if let Some(r) = v.strip_prefix('"') { r.split('"').next().unwrap().to_string() } else { match v.to_lowercase().find(".exe") { Some(e) => v[..e + 4].to_string(), None => v } }; Path::new(&v).exists().then_some(v)
}
pub fn expand(s: &str) -> String { let mut o = String::new(); for (i, p) in s.split('%').enumerate() { if i % 2 == 1 { match std::env::var(p) { Ok(v) => o += &v, Err(_) => { o.push('%'); o += p; o.push('%'); } } } else { o += p; } } o }

/// what a running program is called here: its path, and for Windows' own services also which ones they are
pub fn key(pid: u32, path: &str) -> String {
    if path.is_empty() { return String::new(); } let mut s = services(pid); if !path.to_lowercase().ends_with(r"\svchost.exe") { learn(path, &s); return path.into(); } if s.is_empty() { return path.into(); } s.sort_by_key(|x| x.0.to_lowercase()); format!("{path}|{}", s.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(","))
}
static N: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
pub fn name(key: &str) -> String {
    if let Some(n) = N.lock().unwrap().get_or_insert_default().get(key) { return n.clone(); } let l: Vec<&str> = service_of(key).split(',').filter(|x| !x.is_empty()).collect();
    let n = if l.is_empty() { plain_name(path_of(key)) } else { let t = with(|s| { fresh(s, 300); l.iter().take(2).map(|x| s.titles.get(&x.to_lowercase()).cloned().unwrap_or(x.to_string())).collect::<Vec<_>>().join(", ") }); if l.len() > 2 { format!("{t} and {} more", l.len() - 2) } else { t } }; N.lock().unwrap().get_or_insert_default().insert(key.into(), n.clone()); n
}
/// a service whose file has a name in one word gets the title Windows shows for it: "GamingServices" is "Gaming Services"
fn learn(path: &str, of: &[(String, String)]) { if of.len() != 1 || of[0].1.len() > 50 { return; } let n = name(path); let t = &of[0].1; if n != *t && n.eq_ignore_ascii_case(&t.replace(' ', "")) { N.lock().unwrap().get_or_insert_default().insert(path.into(), t.clone()); } }
fn plain_name(p: &str) -> String { if p.eq_ignore_ascii_case("System") { return "Windows (kernel)".into(); } let f = file_name(p); if f.eq_ignore_ascii_case("svchost.exe") { return "Windows services".into(); } let d = describe(p); if d.chars().count() > 1 && d.chars().count() < 60 { d } else { stem(f).into() } }
pub fn stem(f: &str) -> &str { if f.len() > 4 && f.is_char_boundary(f.len() - 4) && f[f.len() - 4..].eq_ignore_ascii_case(".exe") { &f[..f.len() - 4] } else { f } }
/// what the file says about itself
pub fn describe(p: &str) -> String { file_says(p, "FileDescription") }
pub fn version(p: &str) -> String { file_says(p, "ProductVersion").split(['+', ' ']).next().unwrap_or("").split('.').take(3).collect::<Vec<_>>().join(".") }
fn file_says(p: &str, what: &str) -> String {
    unsafe {
        let w = wide(p); let n = GetFileVersionInfoSizeW(PCWSTR(w.as_ptr()), None); if n == 0 { return String::new(); } let mut b = vec![0u8; n as usize]; if GetFileVersionInfoW(PCWSTR(w.as_ptr()), None, n, b.as_mut_ptr() as *mut _).is_err() { return String::new(); }
        let ask = |k: &str| -> Option<(*const u16, u32)> { let k = wide(k); let (mut q, mut m) = (std::ptr::null_mut(), 0u32); (VerQueryValueW(b.as_ptr() as *const _, PCWSTR(k.as_ptr()), &mut q, &mut m).as_bool() && m > 0).then_some((q as *const u16, m)) }; let mut langs = vec![]; if let Some((q, m)) = ask(r"\VarFileInfo\Translation") { for i in 0..(m / 4) as usize { langs.push(format!("{:04x}{:04x}", *q.add(i * 2), *q.add(i * 2 + 1))); } } langs.extend(["040904b0".into(), "040904e4".into()]);
        for l in langs { if let Some((q, m)) = ask(&format!(r"\StringFileInfo\{l}\{what}")) { let t = from_wide(std::slice::from_raw_parts(q, m as usize)).trim().to_string(); if !t.is_empty() { return t; } } } String::new()
    }
}

/// Windows itself can’t go online without these
const NEED: [&str; 18] = ["dnscache", "dhcp", "nsi", "nlasvc", "netprofm", "bfe", "mpssvc", "rpcss", "rpceptmapper", "dcomlaunch", "winhttpautoproxysvc", "wlansvc", "wcmsvc", "dot3svc", "lsm", "iphlpsvc", "cryptsvc", "sharedaccess"];
const HEART: [&str; 8] = ["system", "svchost.exe", "lsass.exe", "services.exe", "wininit.exe", "winlogon.exe", "csrss.exe", "smss.exe"];
pub fn essential(key: &str) -> bool { let s = service_of(key); if !s.is_empty() { s.split(',').any(|x| NEED.contains(&x.to_lowercase().as_str())) } else { HEART.contains(&file_name(path_of(key)).to_lowercase().as_str()) } }
/// ends a program: a service the proper way, everything else at once
pub fn end(pids: &[u32]) -> Res<usize> {
    if pids.iter().any(|p| *p <= 4) { return Err("This is Windows itself. It can’t be ended.".into()); } if pids.iter().any(|p| *p == std::process::id() || *p == super::core::pid()) { return Err("This is V2Link itself. Use Quit in the menu of its tray icon.".into()); } let (mut done, mut last) = (0, None);
    for p in pids { let l = services(*p); if !l.is_empty() { match l.iter().try_for_each(|s| stop_service(&s.0, &s.1)) { Ok(()) => done += 1, Err(e) => last = Some(e) } continue; } unsafe { use windows::Win32::System::Threading::*; match OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, *p) { Ok(h) => { if TerminateProcess(h, 1).is_ok() { let _ = WaitForSingleObject(h, 4000); done += 1; } else { last = Some("Windows doesn’t allow ending this program.".into()); } let _ = CloseHandle(h); } Err(e) if e.code().0 as u32 == 0x8007_0057 => done += 1, Err(_) => last = Some(if is_admin() { "Windows doesn’t allow ending this program." } else { "Windows doesn’t allow ending this program without administrator rights." }.to_string()) } } }
    match last { Some(e) if done == 0 => Err(e), _ => Ok(done) }
}
fn stop_service(n: &str, title: &str) -> Res<()> {
    unsafe {
        let no = |_| format!("“{title}” can’t be stopped{}.", if is_admin() { "" } else { " without administrator rights" }); let m = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).map_err(no)?; let w = wide(n); let s = OpenServiceW(m, PCWSTR(w.as_ptr()), SERVICE_STOP | SERVICE_QUERY_STATUS); let _ = CloseServiceHandle(m); let s = s.map_err(no)?; let mut st = SERVICE_STATUS::default(); let r = ControlService(s, SERVICE_CONTROL_STOP, &mut st).map_err(no); let mut ok = false;
        if r.is_ok() { for _ in 0..60 { let _ = QueryServiceStatus(s, &mut st); if st.dwCurrentState == SERVICE_STOPPED { ok = true; break; } nap(200); } } let _ = CloseServiceHandle(s); r?; if ok { Ok(()) } else { Err("The service is still stopping.".into()) }
    }
}

/// starts or stops a service
pub fn service(n: &str, on: bool) -> Res<()> { if !on { return stop_service(n, n); } unsafe { let e = |x: windows::core::Error| x.message(); let m = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).map_err(e)?; let w = wide(n); let s = OpenServiceW(m, PCWSTR(w.as_ptr()), SERVICE_START); let _ = CloseServiceHandle(m); let s = s.map_err(e)?; let r = StartServiceW(s, None); let _ = CloseServiceHandle(s); match r { Err(x) if x.code().0 as u32 != 0x8007_0420 => Err(x.message()), _ => Ok(()) } } }
pub fn service_runs(n: &str) -> bool { unsafe { let Ok(m) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) else { return false }; let w = wide(n); let s = OpenServiceW(m, PCWSTR(w.as_ptr()), SERVICE_QUERY_STATUS); let _ = CloseServiceHandle(m); let Ok(s) = s else { return false }; let mut st = SERVICE_STATUS::default(); let r = QueryServiceStatus(s, &mut st); let _ = CloseServiceHandle(s); r.is_ok() && st.dwCurrentState == SERVICE_RUNNING } }
/// how a service starts: 2 by itself, 3 when it is needed, 4 never
pub fn service_start(n: &str) -> Option<u32> { reg_num(HKLM, &format!(r"SYSTEM\CurrentControlSet\Services\{n}"), "Start") }
pub fn service_disabled(n: &str) -> bool { service_start(n) == Some(4) }

// ---------- everything that runs ----------
pub fn processes() -> Vec<(u32, String)> { let mut l = vec![]; unsafe { let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return l }; let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() }; if Process32FirstW(h, &mut e).is_ok() { loop { l.push((e.th32ProcessID, from_wide(&e.szExeFile))); if Process32NextW(h, &mut e).is_err() { break; } } } let _ = CloseHandle(h); } l }
/// all processes of a program: a browser has a dozen, and one of them does the talking
pub fn running(key: &str) -> Vec<u32> { let p = path_of(key); if !service_of(key).is_empty() || !p.contains('\\') { return vec![]; } let f = file_name(p); processes().into_iter().filter(|(i, n)| n.eq_ignore_ascii_case(f) && image(*i).map_or(false, |x| x.eq_ignore_ascii_case(p))).map(|x| x.0).collect() }
#[derive(Clone, Default)] pub struct Prog { pub key: String, pub name: String, pub svc: String, pub pids: Vec<u32> }
/// every program that runs, online or not. V2Link's own are left out
pub fn all() -> Vec<Prog> { let mut m: HashMap<String, Prog> = HashMap::new(); for (pid, _) in processes() { if pid <= 4 { continue; } let Some(p) = image(pid).or_else(|| image_of(pid)) else { continue }; if is_own(&p) { continue; } let k = key(pid, &p); m.entry(k.to_lowercase()).or_insert_with(|| Prog { name: name(&k), svc: services(pid).iter().map(|x| x.1.clone()).collect::<Vec<_>>().join(", "), key: k, pids: vec![] }).pids.push(pid); } m.into_values().collect() }

// ---------- the files of a program ----------
/// "app-1.2.3", "v2.0", "125.0.6422.60": a folder that changes with every update → (what is before the number)
pub fn versioned(d: &str) -> Option<&str> { let l = d.to_lowercase(); let n = if l.starts_with("app-") { 4 } else if l.starts_with('v') { 1 } else { 0 }; let r = &l[n..]; let r = match r.split_once('-') { Some((a, b)) if !b.is_empty() && b.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.') => a, Some(_) => return None, None => r }; let p: Vec<&str> = r.split('.').collect(); ((2..=5).contains(&p.len()) && p.iter().all(|x| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit()))).then(|| &d[..n]) }
/// a path in the folder of the Microsoft Store → (folder of all apps, name, publisher, the rest)
pub fn store(p: &str) -> Option<(&str, &str, &str, &str)> { let i = p.to_lowercase().find(r"\windowsapps\")? + 13; let r = &p[i..]; let e = r.find('\\')?; let q: Vec<&str> = r[..e].split('_').collect(); (q.len() == 5).then(|| (&p[..i - 1], q[0], q[4], &r[e..])) }
/// one name for a program, the same before and after an update. An app from the Store is one program, however many files it has
pub fn same(key: &str) -> String { if let Some((_, n, p, _)) = store(key) { return format!("store:{}_{}", n.to_lowercase(), p.to_lowercase()); } let l = key.to_lowercase(); let n = l.split('\\').count(); l.split('\\').enumerate().map(|(i, d)| if i > 0 && i + 1 < n && versioned(d).is_some() { "*" } else { d }).collect::<Vec<_>>().join("\\") }
fn exes(d: &Path, deep: u8, out: &mut Vec<String>) { let Ok(l) = std::fs::read_dir(d) else { return }; for e in l.flatten() { if out.len() >= 60 { return; } let p = e.path(); if p.is_dir() { if deep < 3 { exes(&p, deep + 1, out); } } else if p.extension().map_or(false, |x| x.eq_ignore_ascii_case("exe")) { out.push(s(&p)); } } }
/// Everything that goes offline together with a program: the file itself, the same file in the folder of another version, and for an app from the Store all its programs
pub fn files(key: &str) -> Vec<String> {
    let p = path_of(key); if p.is_empty() { return vec![]; } let mut l = vec![]; if Path::new(p).exists() { l.push(p.to_string()); }
    if let Some((dir, n, publ, rest)) = store(p) {
        let mut dirs: HashSet<String> = HashSet::new(); for (root, k) in [(HKLM, r"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\PackageRepository\Packages"), (HKCU, r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages")] { for x in reg_names(root, k).0 { let lx = x.to_lowercase(); if lx.starts_with(&format!("{}_", n.to_lowercase())) && lx.ends_with(&format!("_{}", publ.to_lowercase())) && !lx.contains("_~_") && !lx.contains("_split.") { let f = reg_text(root, &format!(r"{k}\{x}"), "Path").or_else(|| reg_text(root, &format!(r"{k}\{x}"), "PackageRootFolder")).unwrap_or(format!(r"{dir}\{x}")); dirs.insert(f.trim_end_matches('\\').to_string()); } } }
        for d in dirs { let one = format!("{d}{rest}"); if Path::new(&one).exists() { l.push(one); } exes(Path::new(&d), 0, &mut l); }
    } else {
        let q: Vec<&str> = p.split('\\').collect(); if let Some(i) = (1..q.len().saturating_sub(1)).rev().find(|i| versioned(q[*i]).is_some()) { let pre = versioned(q[i]).unwrap().to_lowercase(); let base = q[..i].join("\\"); let rest = q[i + 1..].join("\\"); if let Ok(d) = std::fs::read_dir(&base) { for e in d.flatten() { let n = e.file_name().to_string_lossy().into_owned(); if versioned(&n).map_or(false, |x| x.to_lowercase() == pre) { let f = format!(r"{base}\{n}\{rest}"); if Path::new(&f).exists() { l.push(f); } } } } }
    }
    if l.is_empty() { return l; } let mut seen = HashSet::new(); l.retain(|x| seen.insert(x.to_lowercase())); l
}
#[allow(dead_code)] fn _p(_: PWSTR) {}
