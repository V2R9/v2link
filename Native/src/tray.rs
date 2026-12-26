//! The icon near the clock: its menu, its text and its messages. And the shortcut that works from anywhere.
use crate::app::{self, with};
use crate::engine::sys::{go, paths, wide};
use crate::logic::common::now;
use crate::logic::json::*;
use crate::logic::text;
use crate::{flow, win};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 20;
const WM_SAY: u32 = WM_APP + 21;
const WM_FRESH: u32 = WM_APP + 22;
const HOTKEY: i32 = 0x5632;
static HERE: AtomicBool = AtomicBool::new(false);
static TIP_AT: AtomicI64 = AtomicI64::new(0);
static SAY: std::sync::Mutex<Vec<(String, String, bool)>> = std::sync::Mutex::new(vec![]);

/// the pictures inside the program: 1 = not connected, 2 = connected
pub fn icon(on: bool, big: bool) -> HICON { unsafe { let n = if big { GetSystemMetrics(SM_CXICON) } else { GetSystemMetrics(SM_CXSMICON) }; let b: &[u8] = if on { include_bytes!("../../Desktop/assets/v2link-on.ico") } else { include_bytes!("../../Desktop/assets/v2link.ico") }; from_ico(b, n) } }
/// the picture of an .ico file that fits this size best
fn from_ico(b: &[u8], size: i32) -> HICON {
    let u16_ = |i: usize| b[i] as usize | (b[i + 1] as usize) << 8; let u32_ = |i: usize| u16_(i) | u16_(i + 2) << 16; let n = u16_(4); let mut best = (i32::MAX, 0, 0); for k in 0..n { let e = 6 + k * 16; let w = if b[e] == 0 { 256 } else { b[e] as i32 }; let d = if w >= size { w - size } else { (size - w) * 4 }; if d < best.0 { best = (d, u32_(e + 12), u32_(e + 8)); } }
    unsafe { CreateIconFromResourceEx(&b[best.1..best.1 + best.2], true, 0x0003_0000, size, size, LR_DEFAULTCOLOR).unwrap_or_default() }
}
fn data() -> NOTIFYICONDATAW { NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: win::hwnd(), uID: 1, uCallbackMessage: WM_TRAY, ..Default::default() } }
fn put(to: &mut [u16], s: &str) { let v: Vec<u16> = s.encode_utf16().take(to.len() - 1).collect(); to[..v.len()].copy_from_slice(&v); to[v.len()..].fill(0); }
fn state() -> (bool, String) { with_quiet(|a| (a.rt.connected, { let n = a.active_name(); let mut s = if a.rt.connected { format!("V2Link — Connected · {n}") } else { "V2Link — Not connected".into() }; if a.rt.connected { s += &format!("\n↓ {}   ↑ {}\nThis session {}", text::speed(a.rt.down), text::speed(a.rt.up), text::bytes(a.rt.sum.up + a.rt.sum.down)); } s })) }
fn with_quiet<T>(f: impl FnOnce(&mut app::App) -> T) -> T { app::look(f) }
/// (window thread) the icon as it should be now
fn show(add: bool) { unsafe { let (on, tip) = state(); let mut d = data(); d.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP; d.hIcon = icon(on, false); put(&mut d.szTip, &tip); let ok = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &d).as_bool(); if add { HERE.store(ok, Ordering::Relaxed); } let _ = DestroyIcon(d.hIcon); for (big, k) in [(false, ICON_SMALL), (true, ICON_BIG)] { let i = icon(on, big); let old = SendMessageW(win::hwnd(), WM_SETICON, Some(WPARAM(k as usize)), Some(LPARAM(i.0 as isize))); if old.0 != 0 { let _ = DestroyIcon(HICON(old.0 as *mut _)); } } } }
pub fn add() { show(true); }
pub fn remove() { unsafe { if HERE.swap(false, Ordering::Relaxed) { let _ = Shell_NotifyIconW(NIM_DELETE, &data()); } } }
/// connected, server or mode changed (any thread)
pub fn update() { unsafe { let _ = PostMessageW(Some(win::hwnd()), WM_FRESH, WPARAM(0), LPARAM(0)); } win::redraw(); }
/// a message of Windows (any thread)
pub fn notify(title: &str, text: &str, bad: bool) { SAY.lock().unwrap().push((title.into(), text.into(), bad)); unsafe { let _ = PostMessageW(Some(win::hwnd()), WM_SAY, WPARAM(0), LPARAM(0)); } }
pub fn hotkey(on: bool) -> bool { if paths().alone { return true; } unsafe { let _ = UnregisterHotKey(Some(win::hwnd()), HOTKEY); !on || RegisterHotKey(Some(win::hwnd()), HOTKEY, MOD_ALT | MOD_CONTROL | MOD_NOREPEAT, 0x56).is_ok() } }

fn menu() {
    unsafe {
        let (on, busy, mode, active, name, servers) = with_quiet(|a| (a.rt.connected, a.rt.busy, a.s().s("mode").to_string(), a.st.s("activeId").to_string(), a.active_name(), { let mut l: Vec<(String, String)> = vec![]; if a.profiles().len() > 1 { l.push(("auto".into(), "Auto · Best server".into())); } l.extend(a.profiles().iter().filter(|p| !flow::is_notice(p)).take(40).map(|p| (p.s("id").to_string(), p.s("name").to_string()))); l }));
        let Ok(m) = CreatePopupMenu() else { return }; let put = |m: HMENU, id: usize, t: &str, f: MENU_ITEM_FLAGS| { let w = wide(&t.replace('&', "&&")); let _ = AppendMenuW(m, MF_STRING | f, id, PCWSTR(w.as_ptr())); }; let line = |m: HMENU| { let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()); }; let mark = |v: bool| if v { MF_CHECKED } else { MF_UNCHECKED };
        put(m, 9, &if on { format!("Connected · {name}") } else { "Not connected".into() }, MF_GRAYED); line(m); put(m, 1, if on { "Disconnect" } else { "Connect" }, if busy { MF_GRAYED } else { MF_ENABLED });
        let modes = CreatePopupMenu().unwrap_or_default(); for (i, (v, l)) in [("proxy", "System Proxy"), ("tun", "Whole PC"), ("manual", "Ports Only")].iter().enumerate() { put(modes, 20 + i, l, mark(mode == *v)); } let w = wide("Mode"); let _ = AppendMenuW(m, MF_POPUP, modes.0 as usize, PCWSTR(w.as_ptr()));
        if !servers.is_empty() { let sm = CreatePopupMenu().unwrap_or_default(); for (i, (id, n)) in servers.iter().enumerate() { put(sm, 100 + i, n, mark(*id == active)); } let w = wide("Server"); let _ = AppendMenuW(m, MF_POPUP, sm.0 as usize, PCWSTR(w.as_ptr())); }
        line(m); for (i, l) in ["Activity", "Tools", "Firewall", "Settings"].iter().enumerate() { put(m, 30 + i, l, MF_ENABLED); } line(m); put(m, 2, "Open V2Link", MF_ENABLED); let _ = SetMenuDefaultItem(m, 2, 0); put(m, 3, "Quit", MF_ENABLED);
        let mut p = POINT::default(); let _ = GetCursorPos(&mut p); let _ = SetForegroundWindow(win::hwnd()); let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, None, win::hwnd(), None).0 as usize; let _ = DestroyMenu(m);
        match c { 1 => with(flow::click), 2 => app::open_window(), 3 => app::quit(), 20..=22 => with(|a| a.set_mode(["proxy", "tun", "manual"][c - 20])), 30..=33 => { app::open_window(); with(|a| a.go(["network", "tools", "firewall", "settings"][c - 30])) } 100.. => with(|a| a.select(&servers[c - 100].0)), _ => {} }
    }
}
pub fn message(m: u32, w: WPARAM, l: LPARAM) -> bool {
    match m {
        WM_TRAY => match l.0 as u32 & 0xffff { WM_LBUTTONUP => app::toggle_window(), WM_RBUTTONUP | WM_CONTEXTMENU => menu(), WM_MOUSEMOVE => { let t = now(); if t - TIP_AT.swap(t, Ordering::Relaxed) > 900 { show(false); } else { TIP_AT.store(t, Ordering::Relaxed); } } NIN_BALLOONUSERCLICK => app::open_window(), _ => {} },
        WM_FRESH => show(false), WM_SAY => { let l: Vec<_> = std::mem::take(&mut *SAY.lock().unwrap()); for (t, x, bad) in l { let mut d = data(); d.uFlags = NIF_INFO; put(&mut d.szInfoTitle, &t); put(&mut d.szInfo, if x.is_empty() { " " } else { &x }); d.dwInfoFlags = if bad { NIIF_ERROR } else { NIIF_INFO }; unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &d); } } }
        WM_HOTKEY if w.0 as i32 == HOTKEY => { let on = with_quiet(|a| a.rt.connected); notify("V2Link", if on { "Disconnecting…" } else { "Connecting…" }, false); go(|| with(flow::click)); } _ => return false,
    }
    true
}
/// Windows' taskbar has started anew: the icon has to be put there again
pub fn again() { if HERE.load(Ordering::Relaxed) { show(true); } }
#[allow(dead_code)] fn _j() -> Value { json!({}) }
