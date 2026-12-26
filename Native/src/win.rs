//! The window: messages from Windows in, pictures out. Everything here runs on the first thread of the program.
use crate::app;
use crate::ui::edit::{self, Did};
use crate::ui::gfx::*;
use crate::ui::node::*;
use crate::ui::theme::th;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static HWND_: AtomicIsize = AtomicIsize::new(0);
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Windows tells every program that its taskbar has started anew
static TASKBAR: AtomicU32 = AtomicU32::new(0);
static DIRTY: AtomicBool = AtomicBool::new(false);
pub const WM_WAKE: u32 = WM_APP + 1;
/// a picture of the window, for tests
pub static SHOT: std::sync::Mutex<Option<(u32, u32, Vec<u8>)>> = std::sync::Mutex::new(None);
/// the part a test wants to click
pub static WANT: AtomicU64 = AtomicU64::new(0);
pub fn hwnd() -> HWND { HWND(HWND_.load(Ordering::Relaxed) as *mut _) }
/// something changed: draw as soon as there is time (from any thread)
pub fn redraw() { if !DIRTY.swap(true, Ordering::AcqRel) { unsafe { let _ = PostMessageW(Some(hwnd()), WM_WAKE, WPARAM(0), LPARAM(0)); } } }
pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// the main window (0) and the small question near the clock (1)
struct Win { h: HWND, slide: f64, g: Gfx, u: Ui, shown: bool, tip: Option<(u64, f64)>, drag: Drag, clicks: (f64, f32, f32, u8), t0: std::time::Instant, last: f64, tracking: bool }
#[derive(Clone, PartialEq)] enum Drag { No, Text, Bar(u64, f32), Slide(u64) }
thread_local! { static W: RefCell<[Option<Win>; 2]> = const { RefCell::new([None, None]) }; }
fn win_at<T>(i: usize, f: impl FnOnce(&mut Win) -> T) -> Option<T> { W.with(|w| w.try_borrow_mut().ok().and_then(|mut w| w[i].as_mut().map(f))) }
fn win<T>(f: impl FnOnce(&mut Win) -> T) -> Option<T> { win_at(0, f) }

pub fn create(title: &str) -> windows::core::Result<HWND> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); let inst: HINSTANCE = GetModuleHandleW(None)?.into(); let name = w!("V2LinkWindow");
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, style: CS_DBLCLKS, lpfnWndProc: Some(proc), hInstance: inst, hCursor: LoadCursorW(None, IDC_ARROW)?, lpszClassName: name, hbrBackground: CreateSolidBrush(COLORREF(0x000e0c0b)), ..Default::default() });
        let t = wide(title); let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), name, PCWSTR(t.as_ptr()), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 1120, 760, None, None, Some(inst), None)?; HWND_.store(hwnd.0 as isize, Ordering::Relaxed);
        let m = RegisterWindowMessageW(w!("TaskbarCreated")); TASKBAR.store(m, Ordering::Relaxed); for m in [m, crate::tray::WM_TRAY] { let _ = ChangeWindowMessageFilterEx(hwnd, m, MSGFLT_ALLOW, None); } // the taskbar has fewer rights than a V2Link that runs as administrator
        W.with(|x| x.borrow_mut()[0] = Some(Win::new(hwnd))); Ok(hwnd)
    }
}
/// the window as it was left last time, or in the middle of the screen
pub fn first_show() {
    use crate::logic::json::*; let h = hwnd(); let v: Value = std::fs::read_to_string(crate::engine::sys::paths().data.join("window.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    unsafe {
        let k = GetDpiForWindow(h).max(96) as f32 / 96.0; let mut a = RECT::default(); let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut a as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); let (mut w, mut hh) = (((1120.0 * k) as i32).min(a.right - a.left), ((760.0 * k) as i32).min(a.bottom - a.top)); let (mut x, mut y) = (a.left + (a.right - a.left - w) / 2, a.top + (a.bottom - a.top - hh) / 2);
        if v.b("w") { let r = RECT { left: v.i("x") as i32, top: v.i("y") as i32, right: (v.i("x") + v.i("w")) as i32, bottom: (v.i("y") + v.i("h")) as i32 }; if !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() { x = r.left; y = r.top; w = (r.right - r.left).max((860.0 * k) as i32); hh = (r.bottom - r.top).max((600.0 * k) as i32); } }
        let _ = SetWindowPos(h, None, x, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE); let quiet = std::env::var("V2LINK_DEBUG_PORT").is_ok(); let _ = ShowWindow(h, if v.b("max") { SW_SHOWMAXIMIZED } else if quiet { SW_SHOWNOACTIVATE } else { SW_SHOW }); if !quiet { let _ = SetForegroundWindow(h); }
    }
}
pub fn keep_place() { unsafe { let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() }; if GetWindowPlacement(hwnd(), &mut p).is_err() { return; } let r = p.rcNormalPosition; let v = serde_json::json!({ "x": r.left, "y": r.top, "w": r.right - r.left, "h": r.bottom - r.top, "max": p.showCmd == SW_SHOWMAXIMIZED.0 as u32 }); let _ = std::fs::write(crate::engine::sys::paths().data.join("window.json"), v.to_string()); } }
/// another theme, accent, or no movement (any thread)
pub fn look(dark: bool, accent: &str, still: bool) { *LOOK.lock().unwrap() = Some((dark, accent.to_string(), still)); redraw(); }
static LOOK: std::sync::Mutex<Option<(bool, String, bool)>> = std::sync::Mutex::new(None);
fn title_colours() { unsafe { let t = th(); let on = t.dark as i32; let c = t.bg2.0; let c = (c & 255) << 16 | c & 0xff00 | c >> 16 & 255; let _ = DwmSetWindowAttribute(hwnd(), DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as *const _, 4); let _ = DwmSetWindowAttribute(hwnd(), DWMWA_CAPTION_COLOR, &c as *const _ as *const _, 4); } }

pub fn run() {
    unsafe {
        let mut m = MSG::default();
        loop {
            if (0..2).any(|i| win_at(i, |w| w.shown && w.u.moving).unwrap_or(false)) { while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { if m.message == WM_QUIT { return; } let _ = TranslateMessage(&m); DispatchMessageW(&m); } frame(); let _ = DwmFlush(); }
            else {
                if !GetMessageW(&mut m, None, 0, 0).as_bool() { return; } let _ = TranslateMessage(&m); DispatchMessageW(&m);
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { if m.message == WM_QUIT { return; } let _ = TranslateMessage(&m); DispatchMessageW(&m); } if DIRTY.load(Ordering::Acquire) { frame(); }
            }
        }
    }
}

/// builds the page, finds what changed, draws that and shows it
pub fn frame() {
    DIRTY.store(false, Ordering::Release); if let Some((d, a, s)) = LOOK.lock().unwrap().take() { crate::ui::theme::set(d, &a); for i in 0..2 { win_at(i, |w| { w.u.still = s; w.u.items.clear(); w.g.forget(); }); } title_colours(); } let l = std::mem::take(&mut *POST.lock().unwrap()); if !l.is_empty() { win(|w| for f in l { f(&mut w.u) }); } for i in 0..2 { win_at(i, |w| w.frame(i)); }
}
impl Win {
    fn new(h: HWND) -> Win { Win { h, slide: 0.0, g: Gfx::new().unwrap(), u: Ui::default(), shown: false, tip: None, drag: Drag::No, clicks: (0.0, 0.0, 0.0, 0), t0: std::time::Instant::now(), last: 0.0, tracking: false } }
    fn now(&self) -> f64 { self.t0.elapsed().as_secs_f64() * 1000.0 + 1.0 }
    fn frame(&mut self, which: usize) {
        if !self.shown { return; } let mut rc = RECT::default(); unsafe { let _ = GetClientRect(self.h, &mut rc); } let (pw, ph) = (rc.right, rc.bottom); if pw < 8 || ph < 8 { return; } let scale = unsafe { GetDpiForWindow(self.h) }.max(96) as f32 / 96.0; let fresh = (pw, ph) != (self.g.pw, self.g.ph) || scale != self.g.scale;
        if fresh { self.g.resize(pw, ph, scale); self.u.items.clear(); } let now = self.now(); let dt = (now - self.last).min(60.0) as f32; self.last = now; let u = &mut self.u; u.now = now; u.w = pw as f32 / scale; u.h = ph as f32 / scale; u.moving = false; u.wake = 0.0;
        for s in u.sc.values_mut() { let d = s.to - s.y; if d.abs() > 0.4 && !u.still { s.y += d * (1.0 - (-dt / 55.0).exp()); u.moving = true; } else { s.y = s.to; } }
        let tree = if which == 0 { app::view(u) } else { app::view_ask(u) }; let r = R::new(0.0, 0.0, u.w, u.h); u.hits.clear(); u.stops.clear(); u.scrolls.clear(); u.fields.clear(); self.g.next(); if which == 1 { let h = tree.measure(&mut self.g, u.w).1; let want = (h * scale).ceil() as i32; if (want - ph).abs() > 1 { ask_place(self.h, want, 0.0); drop(tree); return self.frame(which); } if self.slide > 0.0 { let t = ((now - self.slide) / 220.0).clamp(0.0, 1.0) as f32; ask_place(self.h, ph, 46.0 * (1.0 - t).powi(3)); if t >= 1.0 { self.slide = 0.0; } else { u.moving = true; } } } tree.place(&mut self.g, u, r, 1);
        let mut p = Paint { g: &mut self.g, u, out: Vec::with_capacity(1200), clip: r, alpha: 1.0 }; p.fill(r, 0.0, th().bg); tree.paint(&mut p, th().label);
        if let Some((id, since)) = self.tip { if let Some(t) = p.u.hits.iter().rev().find(|h| h.id == id).and_then(|h| h.act.tip.clone().map(|t| (t, h.r))) { if now - since < 450.0 { p.u.wake_at(since + 451.0); } else { tooltip(&mut p, &t.0, t.1); } } }
        let out = p.out; if self.u.want != 0 { let id = self.u.want; if let Some(p) = self.u.fields.iter().find(|p| p.id == id).cloned() { self.u.want = 0; self.u.edit = Some(edit::Edit::new(&p, true)); self.u.focus = id; DIRTY.store(true, Ordering::Release); self.u.wake_at(now + 1.0); } } self.u.clean(); let areas = if fresh || self.u.items.is_empty() { vec![r] } else { changes(&self.u.items, &out) }; if !areas.is_empty() { self.g.draw(&out, &areas); unsafe { let dc = GetDC(Some(self.h)); for a in &areas { let (x, y, e, b) = ((a.x * scale).floor() as i32, (a.y * scale).floor() as i32, (a.right() * scale).ceil() as i32, (a.bottom() * scale).ceil() as i32); let _ = BitBlt(dc, x, y, e - x, b - y, Some(self.g.dc()), x, y, SRCCOPY); } ReleaseDC(Some(self.h), dc); } }
        self.u.items = out; self.hover(); let wake = self.u.wake; unsafe { if wake > 0.0 && !self.u.moving { SetTimer(Some(self.h), 1, (wake - now).clamp(1.0, 60000.0) as u32, None); } else { let _ = KillTimer(Some(self.h), 1); } }
    }
    /// everything under the mouse, from the top down to the first wall
    fn under(&self) -> Vec<Hit> { let (x, y) = (self.u.mx, self.u.my); let mut l = vec![]; if self.u.inside { for h in self.u.hits.iter().rev() { if h.r.has(x, y) { l.push(h.clone()); } if h.act.wall && h.r.has(x, y) { break; } } } l }
    /// true: something looks different now
    fn hover(&mut self) -> bool {
        let l = self.under(); let ids: Vec<u64> = l.iter().map(|h| h.id).collect(); let now = self.now(); let tip = l.iter().find(|h| h.act.tip.is_some()).map(|h| h.id); if tip != self.tip.map(|t| t.0) { self.tip = tip.map(|i| (i, now)); if tip.is_some() { self.u.wake_at(now + 451.0); unsafe { SetTimer(Some(self.h), 1, 455, None); } } DIRTY.store(true, Ordering::Release); }
        let track = l.iter().any(|h| h.act.track); if ids != self.u.hovers { self.u.hovers = ids; DIRTY.store(true, Ordering::Release); return true; } track
    }
    fn mouse(&mut self, m: u32, x: f32, y: f32, keep: bool) -> Vec<Todo> {
        self.u.mx = x; self.u.my = y; let mut todo = vec![]; let now = self.now(); self.u.now = now;
        match m {
            WM_MOUSEMOVE => {
                match self.drag.clone() {
                    Drag::Text => { edit::drag(&mut self.g, &mut self.u, x, y); redraw(); }
                    Drag::Bar(id, grab) => if let Some(s) = self.u.sc.get_mut(&id) { let r = self.u.scrolls.iter().find(|q| q.1 == id).map(|q| q.0).unwrap_or_default(); let h = (s.view * s.view / s.full).max(34.0); s.to = ((y - grab - r.y - 3.0) / (s.view - h - 6.0).max(1.0)).clamp(0.0, 1.0) * (s.full - s.view); s.y = s.to; redraw(); },
                    Drag::Slide(id) => if let Some(h) = self.u.hits.iter().find(|h| h.id == id) { if let Some(f) = h.act.slide.clone() { todo.push(Todo::Num(f, ((x - h.full.x) / h.full.w).clamp(0.0, 1.0))); } },
                    Drag::No => {}
                }
                if self.hover() { redraw(); }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let c = &mut self.clicks; c.3 = if now - c.0 < 480.0 && (x - c.1).abs() < 5.0 && (y - c.2).abs() < 5.0 { c.3 % 3 + 1 } else { 1 }; c.0 = now; c.1 = x; c.2 = y; let n = c.3; self.u.ring = false; self.tip = None;
                let l = self.under(); let top = l.iter().find(|h| { let a = &h.act; a.click.is_some() || a.text || a.bar.is_some() || a.slide.is_some() || a.wall || a.twice.is_some() || a.off }); let field = top.filter(|h| h.act.text).map(|h| h.id); if self.u.edit.as_ref().map_or(false, |e| Some(e.id) != field) { if let Some((f, s)) = edit::finish(&mut self.u) { todo.push(Todo::Text(f, s)); } self.u.edit = None; redraw(); }
                if let Some(h) = top { if h.act.off { return todo; } let id = h.id;
                    if let Some(sid) = h.act.bar { if let Some(s) = self.u.sc.get(&sid) { let th = (s.view * s.view / s.full).max(34.0); let ty = h.full.y + 3.0 + (s.view - th - 6.0) * s.y / (s.full - s.view).max(1.0); self.drag = Drag::Bar(sid, if y >= ty && y < ty + th { y - ty } else { th / 2.0 }); } }
                    else if h.act.text { edit::press(&mut self.g, &mut self.u, id, x, y, n, keep); self.drag = Drag::Text; } else if let Some(f) = h.act.slide.clone() { self.drag = Drag::Slide(id); todo.push(Todo::Num(f, ((x - h.full.x) / h.full.w).clamp(0.0, 1.0))); }
                    if n == 2 { if let Some(f) = h.act.twice.clone() { todo.push(Todo::Do(f, h.full)); } } self.u.down = id; unsafe { SetCapture(self.h); } redraw();
                }
            }
            WM_LBUTTONUP => { let d = std::mem::take(&mut self.u.down); let was = std::mem::replace(&mut self.drag, Drag::No); if was == Drag::No && d != 0 { if let Some(h) = self.under().iter().find(|h| h.id == d) { if let Some(f) = h.act.click.clone() { todo.push(Todo::Do(f, h.full)); } } } redraw(); }
            WM_RBUTTONUP => { let l = self.under(); if let Some(h) = l.iter().find(|h| h.act.menu.is_some()) { if h.act.text { if self.u.edit.as_ref().map_or(true, |e| e.id != h.id || e.picked().is_empty()) { edit::press(&mut self.g, &mut self.u, h.id, x, y, 1, false); } } todo.push(Todo::Do(h.act.menu.clone().unwrap(), R::new(x, y, 0.0, 0.0))); } redraw(); }
            _ => {}
        }
        todo
    }
    fn wheel(&mut self, d: f32) { let (x, y) = (self.u.mx, self.u.my); let wall = self.u.hits.iter().rev().find(|h| h.act.wall && h.r.has(x, y)).map(|h| h.full); for (r, id) in self.u.scrolls.iter().rev() { if !r.has(x, y) || wall.map_or(false, |w| !(r.x >= w.x && r.y >= w.y)) { continue; } let s = self.u.sc.get_mut(id).unwrap(); let max = (s.full - s.view).max(0.0); if max < 1.0 || d > 0.0 && s.to <= 0.0 || d < 0.0 && s.to >= max { continue; } s.to = (s.to - d).clamp(0.0, max); self.last = self.now(); redraw(); return; } }
    fn key(&mut self, vk: i32) -> Vec<Todo> {
        let (ctrl, shift) = (down(VK_CONTROL) && !down(VK_MENU), down(VK_SHIFT)); let now = self.now(); self.u.now = now; self.tip = None;
        if self.u.edit.is_some() {
            match edit::key(&mut self.g, &mut self.u, vk, ctrl, shift) {
                Did::Moved => { redraw(); return vec![]; } Did::Changed(f, s) => { redraw(); return vec![Todo::Text(f, s)]; } Did::Enter(f) => { redraw(); return vec![Todo::Do(f, R::default())]; } Did::Leave => { self.u.edit = None; redraw(); return vec![Todo::Key(vk, ctrl, shift)]; } Did::No => {}
            }
        }
        if vk == VK_TAB.0 as i32 && !ctrl {
            let wall = self.u.hits.iter().rposition(|h| h.act.wall); let ok: Vec<u64> = match wall { Some(i) => self.u.hits[i..].iter().map(|h| h.id).collect(), None => vec![] }; let s: Vec<u64> = self.u.stops.iter().copied().filter(|i| wall.is_none() || ok.contains(i)).collect(); if s.is_empty() { return vec![]; }
            let from = self.u.edit.as_ref().map(|e| e.id).unwrap_or(self.u.focus); let told = edit::finish(&mut self.u); let i = s.iter().position(|x| *x == from); let n = s.len(); let j = match i { Some(i) => if shift { (i + n - 1) % n } else { (i + 1) % n }, None => if shift { n - 1 } else { 0 } }; self.u.focus = s[j]; self.u.ring = true;
            if let Some(p) = self.u.fields.iter().find(|p| p.id == s[j]).cloned() { self.u.edit = Some(edit::Edit::new(&p, true)); } self.reveal(s[j]); redraw(); return told.map(|(f, s)| Todo::Text(f, s)).into_iter().collect();
        }
        if self.u.ring && (vk == VK_RETURN.0 as i32 || vk == VK_SPACE.0 as i32) { if let Some(h) = self.u.hits.iter().find(|h| h.id == self.u.focus && !h.act.off) { if let Some(f) = h.act.click.clone() { return vec![Todo::Do(f, h.full)]; } } }
        if self.u.ring { if let Some(h) = self.u.hits.iter().find(|h| h.id == self.u.focus && !h.act.off) { if let Some(f) = h.act.keys.clone() { if (0x25..=0x28).contains(&vk) { return vec![Todo::Arrow(f, vk)]; } } } }
        vec![Todo::Key(vk, ctrl, shift)]
    }
    /// scrolls so that the part with the keyboard can be seen
    fn reveal(&mut self, id: u64) { let Some(h) = self.u.hits.iter().find(|h| h.id == id).map(|h| h.full) else { return }; for (r, s) in self.u.scrolls.iter().rev() { if h.x >= r.x - 1.0 && h.right() <= r.right() + 1.0 { if let Some(sc) = self.u.sc.get_mut(s) { if h.y < r.y + 8.0 { sc.to = (sc.to - (r.y + 8.0 - h.y)).max(0.0); } else if h.bottom() > r.bottom() - 8.0 { sc.to += h.bottom() - r.bottom() + 8.0; } } break; } } }
}
fn tooltip(p: &mut Paint, t: &str, r: R) {
    let mut s = Spec::new(t); s.size = 12.0; s.lines = 0; let (_, w, h) = p.g.text(&s, 300.0); let (bw, bh) = (w + 20.0, h + 12.0); let x = (r.cx() - bw / 2.0).clamp(6.0, (p.u.w - bw - 6.0).max(6.0)); let y = if r.bottom() + bh + 14.0 < p.u.h { r.bottom() + 7.0 } else { (r.y - bh - 7.0).max(4.0) }; let b = R::new(x.round(), y.round(), bw, bh);
    shadow(p, b, 8.0, 0.5); p.fill(b, 8.0, th().glass); p.line(b, 8.0, 1.0, th().line2); p.text(&s, R::new(b.x + 10.0, b.y + 6.0, w + 1.0, h), th().label);
}
/// soft dark edge around something that floats
pub fn shadow(p: &mut Paint, r: R, rad: f32, k: f32) { let a = if th().dark { 0.10 } else { 0.035 }; for i in 0..9 { let d = 2.0 + i as f32 * 3.2; p.fill(R::new(r.x - d, r.y - d + 5.0, r.w + 2.0 * d, r.h + 2.0 * d), rad + d, C::rgb(0).a(a * k * (1.0 - i as f32 / 9.5))); } }
fn down(k: VIRTUAL_KEY) -> bool { unsafe { GetKeyState(k.0 as i32) < 0 } }

enum Todo { Do(H, R), Num(HF, f32), Text(HS, String), Key(i32, bool, bool), Arrow(std::sync::Arc<dyn Fn(&mut app::App, i32) + Send + Sync>, i32) }
fn work(l: Vec<Todo>) { for t in l { app::with(|a| match t { Todo::Do(f, r) => { a.at = r; f(a) } Todo::Num(f, v) => f(a, v), Todo::Text(f, s) => f(a, &s), Todo::Key(k, c, s) => a.key(k, c, s), Todo::Arrow(f, k) => f(a, k) }); } }

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (lx, ly) = ((lp.0 & 0xffff) as i16 as f32, (lp.0 >> 16 & 0xffff) as i16 as f32); let scale = GetDpiForWindow(h).max(96) as f32 / 96.0; let i = (HWND_.load(Ordering::Relaxed) != 0 && h != hwnd()) as usize;
    match m {
        WM_WAKE => { return LRESULT(0); }
        x if x == WM_WAKE + 1 => { edit_now(wp.0 as i32); return LRESULT(0); }
        x if x == WM_WAKE + 2 => { frame(); let p = win_at(i, |w| w.g.pixels()).flatten(); *SHOT.lock().unwrap() = p; return LRESULT(0); }
        x if x == WM_WAKE + 4 => { let id = WANT.load(Ordering::Relaxed); let p = win_at(i, |w| w.u.hits.iter().rev().find(|h| h.id == id && !h.r.empty()).map(|h| (h.r.cx() * scale, h.r.cy() * scale))).flatten(); return LRESULT(p.map_or(-1, |p| (p.1 as isize) << 16 | p.0 as isize)); }
        x if x == WM_WAKE + 3 => { ask_now(wp.0 != 0); return LRESULT(0); }
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE if i == 1 => return LRESULT(3),
        WM_SIZE | WM_SHOWWINDOW | WM_DPICHANGED | WM_GETMINMAXINFO | WM_ACTIVATE | WM_DESTROY | WM_KEYDOWN | WM_CHAR if i == 1 => return DefWindowProcW(h, m, wp, lp),
        WM_CLOSE if i == 1 => { ask(false); return LRESULT(0); }
        WM_PAINT => { let mut ps = PAINTSTRUCT::default(); let dc = BeginPaint(h, &mut ps); let r = ps.rcPaint; let ok = win_at(i, |w| { if w.g.pw > 0 && !w.u.items.is_empty() { let _ = BitBlt(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(w.g.dc()), r.left, r.top, SRCCOPY); true } else { false } }); let _ = EndPaint(h, &ps); if ok == Some(false) { redraw(); } return LRESULT(0); }
        WM_SIZE => { let hidden = wp.0 as u32 == SIZE_MINIMIZED; show(!hidden && IsWindowVisible(h).as_bool()); if !hidden { frame(); } app::with(|a| a.sized(hidden)); return LRESULT(0); }
        WM_SHOWWINDOW => { show(wp.0 != 0 && !IsIconic(h).as_bool()); if wp.0 != 0 { redraw(); } }
        WM_DPICHANGED => { let r = &*(lp.0 as *const RECT); let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE); return LRESULT(0); }
        WM_GETMINMAXINFO => { let i = &mut *(lp.0 as *mut MINMAXINFO); i.ptMinTrackSize = POINT { x: (860.0 * scale) as i32, y: (600.0 * scale) as i32 }; return LRESULT(0); }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP | WM_RBUTTONUP => {
            if m == WM_LBUTTONUP { let _ = ReleaseCapture(); } let l = win_at(i, |w| { w.u.inside = true; if !w.tracking { w.tracking = true; let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }); } w.mouse(m, lx / scale, ly / scale, wp.0 & 4 != 0) }); work(l.unwrap_or_default()); return LRESULT(0);
        }
        WM_MOUSELEAVE => { win_at(i, |w| { w.u.inside = false; w.tracking = false; w.tip = None; w.hover(); }); redraw(); return LRESULT(0); }
        WM_MOUSEWHEEL => { let d = (wp.0 >> 16 & 0xffff) as i16 as f32 / 120.0 * 96.0; win_at(i, |w| w.wheel(d)); return LRESULT(0); }
        WM_SETCURSOR if lp.0 as u32 & 0xffff == HTCLIENT => { let c = win_at(i, |w| { let l = w.under(); if w.drag == Drag::Text || l.first().map_or(false, |x| x.act.text) { 1 } else if l.iter().any(|x| x.act.hand && !x.act.off) { 2 } else { 0 } }).unwrap_or(0); SetCursor(Some(LoadCursorW(None, [IDC_ARROW, IDC_IBEAM, IDC_HAND][c]).unwrap())); return LRESULT(1); }
        WM_KEYDOWN | WM_SYSKEYDOWN => { let k = wp.0 as i32; if m == WM_KEYDOWN { let l = win_at(i, |w| w.key(k)); work(l.unwrap_or_default()); return LRESULT(0); } }
        WM_CHAR => { let l = win_at(i, |w| { w.u.now = w.now(); match edit::typed(&mut w.u, wp.0 as u16) { Did::Changed(f, s) => { redraw(); vec![Todo::Text(f, s)] } Did::Moved => { redraw(); vec![] } _ => vec![] } }); work(l.unwrap_or_default()); return LRESULT(0); }
        WM_TIMER if wp.0 == 1 => { let _ = KillTimer(Some(h), 1); redraw(); return LRESULT(0); }
        WM_ACTIVATE => { let on = wp.0 & 0xffff != 0; win_at(i, |w| w.u.active = on); app::with(|a| a.focused(on)); redraw(); }
        WM_CLOSE => { app::with(|a| a.closing()); return LRESULT(0); }
        WM_DESTROY => { PostQuitMessage(0); return LRESULT(0); }
        x if i == 0 && x != 0 && x == TASKBAR.load(Ordering::Relaxed) => crate::tray::again(),
        _ => if i == 0 { if let Some(r) = app::message(h, m, wp, lp) { return r; } },
    }
    DefWindowProcW(h, m, wp, lp)
}
/// a window that nobody sees keeps no pictures
fn show(on: bool) { SHOWN.store(on, Ordering::Relaxed); win(|w| { if w.shown != on { w.shown = on; if !on { w.g.rest(); w.u.items = vec![]; w.u.hits = vec![]; w.u.fields = vec![]; w.u.moving = false; w.u.inside = false; w.u.hovers.clear(); } } }); }
/// (any thread) somebody can see the window
pub fn shown() -> bool { SHOWN.load(Ordering::Relaxed) }

// ---------- the small question near the clock ----------
/// (any thread) shows it, or takes it away. It never takes the keyboard from the program you are using
pub fn ask(on: bool) { unsafe { let _ = PostMessageW(Some(hwnd()), WM_WAKE + 3, WPARAM(on as usize), LPARAM(0)); } }
pub fn asking() -> bool { ASKING.load(Ordering::Relaxed) }
static ASKING: AtomicBool = AtomicBool::new(false);
pub static ASK_HWND: AtomicIsize = AtomicIsize::new(0);
const ASK_W: f32 = 396.0;
fn ask_place(h: HWND, height: i32, down: f32) { unsafe { let mut a = RECT::default(); let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut a as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); let k = GetDpiForWindow(h).max(96) as f32 / 96.0; let (w, m) = ((ASK_W * k) as i32, (14.0 * k) as i32); let _ = SetWindowPos(h, Some(HWND_TOPMOST), a.right - w - m, a.bottom - height - m + (down * k) as i32, w, height, SWP_NOACTIVATE); } }
fn ask_now(on: bool) {
    let old = win_at(1, |w| w.h); if !on { ASKING.store(false, Ordering::Relaxed); if let Some(h) = old { W.with(|w| if let Ok(mut w) = w.try_borrow_mut() { w[1] = None; }); unsafe { let _ = DestroyWindow(h); } } return; } if old.is_some() { return redraw(); }
    unsafe {
        let Ok(inst) = GetModuleHandleW(None) else { return }; let inst: HINSTANCE = inst.into(); let Ok(h) = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("V2LinkWindow"), w!("V2Link"), WS_POPUP, -4000, -4000, 396, 230, None, None, Some(inst), None) else { return }; let round = 2i32; let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, 4); let mut w = Win::new(h); w.shown = true; w.u.still = win(|x| x.u.still).unwrap_or(false); w.slide = if w.u.still { 0.0 } else { w.now() }; let k = GetDpiForWindow(h).max(96) as f32 / 96.0; ask_place(h, (230.0 * k) as i32, 46.0); W.with(|x| if let Ok(mut x) = x.try_borrow_mut() { x[1] = Some(w); }); ASK_HWND.store(h.0 as isize, Ordering::Relaxed); ASKING.store(true, Ordering::Relaxed); frame(); let _ = ShowWindow(h, SW_SHOWNOACTIVATE); redraw();
    }
}
static POST: std::sync::Mutex<Vec<Box<dyn FnOnce(&mut Ui) + Send>>> = std::sync::Mutex::new(vec![]);
/// (any thread) runs on the window's thread, before the next picture
pub fn post(f: impl FnOnce(&mut Ui) + Send + 'static) { POST.lock().unwrap().push(Box::new(f)); redraw(); }
pub fn focus(key: &str) { let id = hash(key); post(move |u| u.want = id); }
/// does the menu's command to the field that has the caret
pub fn edit_key(vk: i32) { unsafe { let _ = PostMessageW(Some(hwnd()), WM_WAKE + 1, WPARAM(vk as usize), LPARAM(0)); } }
fn edit_now(vk: i32) { let l = win(|w| { w.u.now = w.now(); match edit::key(&mut w.g, &mut w.u, vk, true, false) { Did::Changed(f, s) => vec![Todo::Text(f, s)], _ => vec![] } }); redraw(); work(l.unwrap_or_default()); }

pub fn clipboard() -> String { unsafe { if OpenClipboard(Some(hwnd())).is_err() { return String::new(); } let mut s = String::new(); if let Ok(h) = GetClipboardData(13) { let p = GlobalLock(HGLOBAL(h.0)) as *const u16; if !p.is_null() { let mut n = 0; while *p.add(n) != 0 { n += 1; } s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n)); let _ = GlobalUnlock(HGLOBAL(h.0)); } } let _ = CloseClipboard(); s } }
pub fn copy(s: &str) { unsafe { let v = wide(s); if OpenClipboard(Some(hwnd())).is_err() { return; } let _ = EmptyClipboard(); if let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2) { let p = GlobalLock(m) as *mut u16; std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len()); let _ = GlobalUnlock(m); let _ = SetClipboardData(13, Some(HANDLE(m.0))); } let _ = CloseClipboard(); } }
