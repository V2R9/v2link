//! Only for a test copy (V2LINK_DATA and V2LINK_DEBUG_PORT are set): moves its mouse, types and takes pictures, without touching the PC's own mouse.
use crate::win;
use std::io::{BufRead, BufReader, Write};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn start(port: u16) { std::thread::spawn(move || { let Ok(l) = std::net::TcpListener::bind(("127.0.0.1", port)) else { return }; for c in l.incoming().flatten() { let mut out = c.try_clone().unwrap(); for line in BufReader::new(c).lines() { let Ok(line) = line else { break }; let r = one(line.trim()); if out.write_all((r + "\n").as_bytes()).is_err() { break; } } } }); }
fn send(m: u32, w: usize, l: isize) { unsafe { SendMessageW(win::hwnd(), m, Some(WPARAM(w)), Some(LPARAM(l))); } }
fn one(line: &str) -> String {
    let (c, rest) = line.split_once(' ').unwrap_or((line, "")); let n: Vec<f32> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect(); let k = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(win::hwnd()) }.max(96) as f32 / 96.0; let at = |i: usize| (((n.get(i + 1).copied().unwrap_or(0.0) * k) as i32 as isize) << 16) | ((n.get(i).copied().unwrap_or(0.0) * k) as i32 as isize & 0xffff); // points, as in the code
    match c {
        "move" => send(WM_MOUSEMOVE, 0, at(0)), "click" => { send(WM_MOUSEMOVE, 0, at(0)); send(WM_LBUTTONDOWN, 1, at(0)); send(WM_LBUTTONUP, 0, at(0)); } "drag" => { send(WM_MOUSEMOVE, 0, at(0)); send(WM_LBUTTONDOWN, 1, at(0)); send(WM_MOUSEMOVE, 1, at(2)); send(WM_LBUTTONUP, 0, at(2)); } "menu" => { send(WM_MOUSEMOVE, 0, at(0)); send(WM_RBUTTONUP, 0, at(0)); }
        "wheel" => { send(WM_MOUSEMOVE, 0, at(0)); send(WM_MOUSEWHEEL, ((n.get(2).copied().unwrap_or(-1.0) * 120.0) as i16 as u16 as usize) << 16, 0); } "key" => send(WM_KEYDOWN, n[0] as usize, 0), "type" => for u in rest.encode_utf16() { send(WM_CHAR, u as usize, 0); },
        "size" => unsafe { let _ = SetWindowPos(win::hwnd(), None, 0, 0, (n[0] * k) as i32, (n[1] * k) as i32, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE); }, "wait" => std::thread::sleep(std::time::Duration::from_millis(n[0] as u64)),
        "shot" | "shotask" => { if c == "shot" { send(win::WM_WAKE + 2, 0, 0) } else { unsafe { SendMessageW(HWND(win::ASK_HWND.load(std::sync::atomic::Ordering::Relaxed) as *mut _), win::WM_WAKE + 2, Some(WPARAM(0)), Some(LPARAM(0))); } } let Some((w, h, d)) = win::SHOT.lock().unwrap().take() else { return "no picture".into() }; let mut rgb = Vec::with_capacity((w * h * 3 + h) as usize); for y in 0..h as usize { rgb.push(0); for p in d[y * w as usize * 4..(y + 1) * w as usize * 4].chunks(4) { rgb.extend([p[2], p[1], p[0]]); } } return match std::fs::write(rest, png(w, h, &rgb)) { Ok(_) => format!("{w} x {h}"), Err(e) => e.to_string() }; }
        "press" => { win::WANT.store(crate::ui::gfx::hash(rest), std::sync::atomic::Ordering::Relaxed); let p = unsafe { SendMessageW(win::hwnd(), win::WM_WAKE + 4, Some(WPARAM(0)), Some(LPARAM(0))) }.0; if p < 0 { return "not there".into(); } send(WM_MOUSEMOVE, 0, p); send(WM_LBUTTONDOWN, 1, p); send(WM_LBUTTONUP, 0, p); }
        "ask" => crate::engine::guard::pretend(rest),
        _ => return crate::app::debug(c, rest),
    }
    "ok".into()
}
/// rows of red, green, blue, each after a 0
fn png(w: u32, h: u32, raw: &[u8]) -> Vec<u8> {
    let mut o = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10]; let mut part = |t: &[u8], d: &[u8]| { o.extend((d.len() as u32).to_be_bytes()); let mut c = t.to_vec(); c.extend(d); let mut k = !0u32; for b in &c { k ^= *b as u32; for _ in 0..8 { k = k >> 1 ^ (0xEDB8_8320 & (0u32.wrapping_sub(k & 1))); } } o.extend(c); o.extend((!k).to_be_bytes()); };
    let mut i = w.to_be_bytes().to_vec(); i.extend(h.to_be_bytes()); i.extend([8, 2, 0, 0, 0]); part(b"IHDR", &i); part(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(raw, 4)); part(b"IEND", b""); o
}

/// what needs administrator rights: "guard {json}", "decide allow C:\\x.exe", "guards", "sync", "kill on", "rules", "exact name"
pub fn admin(r: &str) -> String {
    use crate::engine::{core, firewall, guard, programs, sys, traffic}; use crate::logic::json::*; let (c, rest) = r.split_once(' ').unwrap_or((r, ""));
    match c {
        "guard" => serde_json::from_str::<Value>(rest).map_or("no json".into(), |v| format!("{:?}", guard::set(&v))), "decide" => { let (a, p) = rest.split_once(' ').unwrap_or((rest, "")); format!("{:?}", guard::decide(p, a, 0)) }
        "guards" => { let v = guard::view(); format!("mode {} active {} error {:?} blocked {} waiting {:?} rules {:?}", v.mode, v.active, v.error, v.blocked, v.waiting.iter().map(|w| (w.name.clone(), w.count, w.dests.first().map(|d| (d.ip.clone(), d.port, d.host.clone())))).collect::<Vec<_>>(), v.rules.iter().map(|r| (r.name.clone(), r.action.clone())).collect::<Vec<_>>()) }
        "sync" => format!("{:?}", crate::pages::firewall::sync_now().map(|d| (d.rules, d.off))), "kill" => format!("{:?}", firewall::kill_switch(rest == "on", &crate::app::look(|a| a.st.at("firewall").clone()))), "rules" => format!("{:?}", firewall::list().iter().map(|h| (h.name.clone(), h.block, h.on)).collect::<Vec<_>>()),
        "exact" => format!("running {} {:?}", traffic::running(), traffic::rates().into_iter().filter(|x| x.0.to_lowercase().contains(&rest.to_lowercase())).map(|(k, v)| (programs::name(&k), v.0 as i64, v.1 as i64)).collect::<Vec<_>>()), "card" => format!("{} up {}", core::card_name(), core::card_up(core::card_name())), "who" => format!("admin {} exe {}", sys::is_admin(), sys::s(&sys::paths().exe)), _ => "?".into(),
    }
}
