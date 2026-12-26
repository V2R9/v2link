//! Files, processes, the registry, the log: the small things everything else needs from Windows.
use crate::logic::parser::Res;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub struct Paths { pub exe: PathBuf, pub app: PathBuf, pub data: PathBuf, pub run: PathBuf, pub logs: PathBuf, pub local: PathBuf, pub alone: bool, pub suffix: String }
/// %APPDATA%\V2Link holds the settings and logs. V2LINK_DATA names another folder: a second, separate copy for testing, which leaves Windows' own settings alone.
pub fn paths() -> &'static Paths {
    static P: OnceLock<Paths> = OnceLock::new();
    P.get_or_init(|| {
        let env = |k: &str| std::env::var(k).unwrap_or_default(); let exe = std::env::current_exe().unwrap_or_default(); let own = env("V2LINK_DATA"); let data = if own.is_empty() { PathBuf::from(env("APPDATA")).join("V2Link") } else { PathBuf::from(&own) };
        let p = Paths { app: exe.parent().map(Path::to_path_buf).unwrap_or_default(), exe, run: data.join("run"), logs: data.join("logs"), local: PathBuf::from(env("LOCALAPPDATA")).join("V2Link Desktop"), alone: !own.is_empty(), suffix: if own.is_empty() { String::new() } else { format!(".{:x}", crate::ui::gfx::hash(own.to_lowercase()) as u32) }, data };
        let _ = fs::create_dir_all(&p.run); let _ = fs::create_dir_all(&p.logs); p
    })
}
/// xray.exe, the lists of addresses and sites, wintun.dll: beside the program, or in %LOCALAPPDATA%
pub fn core_dir() -> PathBuf { let beside = paths().app.join("core"); if beside.join("xray.exe").exists() { beside } else { paths().local.join("core") } }
pub fn xray() -> PathBuf { core_dir().join("xray.exe") }
pub fn s(p: &Path) -> String { p.to_string_lossy().into_owned() }
pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
pub fn from_wide(b: &[u16]) -> String { String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]) }
/// runs on a thread of its own
pub fn go(f: impl FnOnce() + Send + 'static) { fn run(f: Box<dyn FnOnce() + Send>) { let _ = std::thread::Builder::new().stack_size(1 << 20).spawn(f); } run(Box::new(f)) }
pub fn nap(ms: u64) { std::thread::sleep(std::time::Duration::from_millis(ms)); }

pub fn stamp() -> String { let t = unsafe { GetLocalTime() }; format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond) }
pub fn app_log() -> PathBuf { paths().logs.join("app.log") }
pub fn log(msg: impl AsRef<str>) {
    static L: Mutex<()> = Mutex::new(()); let _g = L.lock(); let f = app_log(); if fs::metadata(&f).map_or(false, |m| m.len() > 1_000_000) { let _ = fs::rename(&f, paths().logs.join("app.log.old")); }
    if let Ok(mut o) = fs::OpenOptions::new().append(true).create(true).share_mode(7).open(&f) { let _ = o.write_all(format!("{}  {}\r\n", stamp(), msg.as_ref()).as_bytes()); }
}
/// the last lines of a file that somebody may be writing to
pub fn tail(p: &Path, lines: usize) -> String {
    let Ok(mut f) = fs::OpenOptions::new().read(true).share_mode(7).open(p) else { return String::new() }; let n = f.metadata().map_or(0, |m| m.len()); let _ = f.seek(SeekFrom::Start(n.saturating_sub(256 * 1024))); let mut b = vec![]; let _ = f.read_to_end(&mut b); let t = String::from_utf8_lossy(&b); let l: Vec<&str> = t.lines().collect(); l[l.len().saturating_sub(lines)..].join("\n")
}
/// empties a file that somebody may be writing to
pub fn empty(p: &Path) { if let Ok(f) = fs::OpenOptions::new().write(true).share_mode(7).open(p) { let _ = f.set_len(0); } }
/// never leaves half a file behind, and keeps the one before as .bak
pub fn write_atomic(p: &Path, text: &str) -> Res<()> { let mut t = p.as_os_str().to_owned(); t.push(".tmp"); let mut b = p.as_os_str().to_owned(); b.push(".bak"); let e = |x: std::io::Error| x.to_string(); fs::write(&t, text).map_err(e)?; if p.exists() { let _ = fs::copy(p, &b); } fs::rename(&t, p).map_err(e) }

pub fn is_admin() -> bool {
    static A: OnceLock<bool> = OnceLock::new();
    *A.get_or_init(|| unsafe { let mut t = HANDLE::default(); if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() { return false; } let mut e = TOKEN_ELEVATION::default(); let mut n = 0; let ok = GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as *mut _), size_of::<TOKEN_ELEVATION>() as u32, &mut n).is_ok(); let _ = CloseHandle(t); ok && e.TokenIsElevated != 0 })
}

// ---------- other programs ----------
/// a program without a window
pub fn cmd(exe: impl AsRef<Path>) -> Command { let mut c = Command::new(exe.as_ref()); c.creation_flags(0x0800_0000).stdin(Stdio::null()); c }
/// runs a program to its end → (exit code, everything it said)
pub fn run(mut c: Command, ms: u32) -> Res<(i32, String)> {
    let (mut r, w) = std::io::pipe().map_err(|e| e.to_string())?; c.stdout(w.try_clone().map_err(|e| e.to_string())?).stderr(w); let mut p = c.spawn().map_err(|e| e.to_string())?; drop(c); let id = p.id(); let t = std::thread::spawn(move || { let mut b = vec![]; let _ = r.read_to_end(&mut b); String::from_utf8_lossy(&b).into_owned() });
    if !wait(id, ms) { let _ = p.kill(); let _ = p.wait(); return Err("It took too long".into()); } let code = p.wait().map_err(|e| e.to_string())?.code().unwrap_or(-1); Ok((code, t.join().unwrap_or_default()))
}
/// true when the process has ended within this time
pub fn wait(pid: u32, ms: u32) -> bool { unsafe { match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) { Ok(h) => { let r = WaitForSingleObject(h, ms); let _ = CloseHandle(h); r == WAIT_OBJECT_0 } Err(_) => true } } }
/// programs in this job end together with V2Link, also when it crashes
pub fn adopt(pid: u32) {
    static J: OnceLock<usize> = OnceLock::new();
    unsafe {
        let j = *J.get_or_init(|| { let Ok(h) = CreateJobObjectW(None, PCWSTR::null()) else { return 0 }; let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default(); i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE; let _ = SetInformationJobObject(h, JobObjectExtendedLimitInformation, &i as *const _ as *const _, size_of_val(&i) as u32); h.0 as usize });
        if j != 0 { if let Ok(p) = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) { let _ = AssignProcessToJobObject(HANDLE(j as *mut _), p); let _ = CloseHandle(p); } }
    }
}
/// where a process was started from
pub fn image(pid: u32) -> Option<String> { unsafe { let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?; let mut b = [0u16; 1024]; let mut n = b.len() as u32; let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n); let _ = CloseHandle(h); r.ok()?; Some(String::from_utf16_lossy(&b[..n as usize])) } }
/// opens a link, a folder or a program the way Windows does
pub fn open(what: &str, args: &str, verb: &str) -> bool { super::setup::com(|| open_now(what, args, verb)) } // the shell wants COM on its thread
fn open_now(what: &str, args: &str, verb: &str) -> bool { unsafe { use windows::Win32::UI::Shell::ShellExecuteW; let (a, b, c) = (wide(what), wide(args), wide(verb)); let r = ShellExecuteW(None, if verb.is_empty() { PCWSTR::null() } else { PCWSTR(c.as_ptr()) }, PCWSTR(a.as_ptr()), if args.is_empty() { PCWSTR::null() } else { PCWSTR(b.as_ptr()) }, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL); r.0 as usize > 32 } }

// ---------- the registry ----------
pub const HKCU: HKEY = HKEY_CURRENT_USER;
pub const HKLM: HKEY = HKEY_LOCAL_MACHINE;
pub fn reg_text(root: HKEY, key: &str, name: &str) -> Option<String> {
    let (k, n) = (wide(key), wide(name)); let mut size = 0u32; unsafe { let f = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_RT_REG_MULTI_SZ; RegGetValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), f, None, None, Some(&mut size)).ok().ok()?; let mut b = vec![0u16; size as usize / 2 + 1]; RegGetValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), f, None, Some(b.as_mut_ptr() as *mut _), Some(&mut size)).ok().ok()?; Some(from_wide(&b)) }
}
pub fn reg_num(root: HKEY, key: &str, name: &str) -> Option<u32> { let (k, n) = (wide(key), wide(name)); let (mut v, mut size) = (0u32, 4u32); unsafe { RegGetValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut size)).ok().ok()? }; Some(v) }
pub fn reg_bytes(root: HKEY, key: &str, name: &str) -> Option<Vec<u8>> { let (k, n) = (wide(key), wide(name)); let mut size = 0u32; unsafe { RegGetValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_ANY, None, None, Some(&mut size)).ok().ok()?; let mut b = vec![0u8; size as usize]; RegGetValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_ANY, None, Some(b.as_mut_ptr() as *mut _), Some(&mut size)).ok().ok()?; b.truncate(size as usize); Some(b) } }
fn reg_set(root: HKEY, key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Res<()> { let (k, n) = (wide(key), wide(name)); let e = unsafe { RegSetKeyValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), kind.0, Some(data.as_ptr() as *const _), data.len() as u32) }; if e.is_ok() { Ok(()) } else { Err(e.to_hresult().message()) } }
pub fn reg_set_text(root: HKEY, key: &str, name: &str, v: &str) -> Res<()> { let b: Vec<u8> = wide(v).iter().flat_map(|c| c.to_le_bytes()).collect(); reg_set(root, key, name, REG_SZ, &b) }
pub fn reg_set_num(root: HKEY, key: &str, name: &str, v: u32) -> Res<()> { reg_set(root, key, name, REG_DWORD, &v.to_le_bytes()) }
pub fn reg_set_bytes(root: HKEY, key: &str, name: &str, v: &[u8]) -> Res<()> { reg_set(root, key, name, REG_BINARY, v) }
/// true when it was there
pub fn reg_del(root: HKEY, key: &str, name: &str) -> bool { let (k, n) = (wide(key), wide(name)); unsafe { RegDeleteKeyValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr())).is_ok() } }
pub fn reg_del_tree(root: HKEY, key: &str) -> bool { let k = wide(key); unsafe { RegDeleteTreeW(root, PCWSTR(k.as_ptr())).is_ok() } }
/// names below a key: (keys, values)
pub fn reg_names(root: HKEY, key: &str) -> (Vec<String>, Vec<String>) {
    let k = wide(key); let (mut keys, mut vals) = (vec![], vec![]);
    unsafe {
        let mut h = HKEY::default(); if RegOpenKeyExW(root, PCWSTR(k.as_ptr()), None, KEY_READ, &mut h).is_err() { return (keys, vals); }
        for i in 0.. { let mut b = [0u16; 260]; let mut n = 260; if RegEnumKeyExW(h, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_err() { break; } keys.push(from_wide(&b)); }
        for i in 0.. { let mut b = vec![0u16; 16384]; let mut n = 16384; if RegEnumValueW(h, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_err() { break; } vals.push(from_wide(&b)); } let _ = RegCloseKey(h);
    }
    (keys, vals)
}

/// all values of a key that are texts: (name, text)
pub fn reg_values(root: HKEY, key: &str) -> Vec<(String, String)> {
    let k = wide(key); let mut l = vec![]; unsafe { let mut h = HKEY::default(); if RegOpenKeyExW(root, PCWSTR(k.as_ptr()), None, KEY_READ, &mut h).is_err() { return l; } let (mut nb, mut db) = (vec![0u16; 16384], vec![0u16; 32768]); for i in 0.. { let (mut n, mut d) = (nb.len() as u32, db.len() as u32 * 2); let mut t = 0u32; let r = RegEnumValueW(h, i, Some(PWSTR(nb.as_mut_ptr())), &mut n, None, Some(&mut t), Some(db.as_mut_ptr() as *mut u8), Some(&mut d)); if r == windows::Win32::Foundation::ERROR_MORE_DATA { continue; } if r.is_err() { break; } if t == 1 || t == 2 { l.push((from_wide(&nb[..n as usize]), from_wide(&db[..d as usize / 2]))); } } let _ = RegCloseKey(h); } l
}

// ---------- dates ----------
/// a moment as this PC's clock shows it
pub fn local(ms: i64) -> SYSTEMTIME { use windows::Win32::System::Time::*; unsafe { let t = (ms + 11_644_473_600_000) as u64 * 10_000; let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }; let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default()); let _ = FileTimeToSystemTime(&f, &mut u); let _ = SystemTimeToTzSpecificLocalTime(None, &u, &mut l); l } }
