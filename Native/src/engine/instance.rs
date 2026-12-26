//! Only one V2Link runs. A second start hands its link to the first one and ends.
use super::programs;
use super::setup::link_of;
use super::sys::*;
use crate::app::{self, Ev};
use std::io::{Read, Write};
use std::os::windows::io::FromRawHandle;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::*;
fn pipe() -> String { format!(r"\\.\pipe\V2Link.Desktop.Pipe{}", paths().suffix) }
/// false: another one is here, and it was told
pub fn only(args: &[String]) -> bool {
    let n = wide(&format!(r"Local\V2Link.Desktop.SingleInstance{}", paths().suffix)); let h = unsafe { let p = PCWSTR(n.as_ptr()); CreateMutexW(None, false, p).or_else(|e| if e.code() == ERROR_ACCESS_DENIED.to_hresult() { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE | SYNCHRONIZATION_ACCESS_RIGHTS(1), false, p) } else { Err(e) }) };
    let mine = |ms: u32| match &h { Ok(h) => { let r = unsafe { WaitForSingleObject(*h, ms) }; r == WAIT_OBJECT_0 || r == WAIT_ABANDONED } Err(e) => e.code() != ERROR_ACCESS_DENIED.to_hresult() }; if mine(if args.iter().any(|a| a == "--restart") { 8000 } else { 0 }) { return true; }
    // Another version runs, from another file: this one would only bring up that one's window, and look like it
    if args.is_empty() && !paths().alone { while let Some(v) = other_version() { if !ask(&v) { return false; } if mine(6000) { return true; } } }
    let t = link_of(args).map_or("show".to_string(), |l| format!("open {l}")); for _ in 0..20 { if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(pipe()) { let _ = f.write_all(t.as_bytes()); break; } nap(100); } false
}
fn other_version() -> Option<String> { let exe = s(&paths().exe); programs::processes().into_iter().filter(|(p, n)| *p != std::process::id() && { let n = n.to_lowercase(); n.starts_with("v2link") && n.ends_with(".exe") }).filter_map(|(p, _)| image(p)).filter(|p| !p.eq_ignore_ascii_case(&exe)).map(|p| programs::version(&p)).find(|v| !v.is_empty() && v != VERSION) }
/// true: try again
fn ask(v: &str) -> bool { use windows::Win32::UI::WindowsAndMessaging::*; let (t, x) = (wide(&format!("V2Link {VERSION}")), wide(&format!("V2Link {v} is still running, so version {VERSION} can’t start yet.\n\nRight-click the V2Link icon near the clock and choose Quit. Then press Retry."))); unsafe { MessageBoxW(None, PCWSTR(x.as_ptr()), PCWSTR(t.as_ptr()), MB_RETRYCANCEL | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST) == IDRETRY } }
/// listens for a second start
pub fn serve() {
    unsafe {
        let sd = wide("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)"); let mut d = PSECURITY_DESCRIPTOR::default(); let _ = ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sd.as_ptr()), 1, &mut d, None); let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: d.0, bInheritHandle: false.into() }; let n = wide(&pipe());
        loop {
            let h = CreateNamedPipeW(PCWSTR(n.as_ptr()), PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 256, 4096, 0, Some(&sa)); if h.is_invalid() { nap(2000); continue; } let ok = ConnectNamedPipe(h, None).is_ok() || GetLastError() == ERROR_PIPE_CONNECTED; let mut f = std::fs::File::from_raw_handle(h.0); if !ok { continue; }
            let mut b = vec![]; let _ = (&mut f).take(256 * 1024).read_to_end(&mut b); let _ = DisconnectNamedPipe(h); let t = String::from_utf8_lossy(&b).trim().to_string(); if t.starts_with("show") { app::open_window(); } else if let Some(l) = t.strip_prefix("open ") { app::event(Ev::Open(l.to_string())); }
        }
    }
}
