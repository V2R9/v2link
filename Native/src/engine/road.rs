//! The last stretch between the VPN engine and the network cards, used when this PC has more than one internet connection or when the ping
//! should stay low under load. The engine dials through it (a SOCKS port on this PC, with a password). For every connection it chooses a
//! card, tries the next one at once when that card doesn’t answer, and never sends faster than the line can carry, so the queue stays
//! here, where calls and games may overtake, and not in the modem. All of it runs on one thread.
use super::aio::{self, blocking, both, sleep, small, spawn, within, Bell, Buf, Got, Loop, Sock, BUF};
use super::links::{self, Stat};
use super::nettools::ping;
use super::sys::{go, log};
use super::tls::{hex, random};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::os::windows::io::IntoRawSocket;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Networking::WinSock::{SOCKET, SOL_SOCKET, SO_RCVBUF, SO_SNDBUF};

/// what a connection is for: v = through the VPN, u = only uploads (XHTTP with a separate download connection), s = steady (calls, games, DNS), d = without the VPN, t = a test
const KINDS: &[u8] = b"vusdt";
fn now() -> u64 { static Z: OnceLock<Instant> = OnceLock::new(); Z.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1000 }
struct Conn { a: Sock, b: Sock, big: Cell<u64>, test: bool, calm: bool }
impl Conn { fn close(&self) { if self.test { self.b.drop_now(); } self.a.close(); self.b.close(); } }

struct Lane { id: String, name: String, index: u32, cost: f64, ip: Ipv4Addr, down: Cell<u64>, up: Cell<u64>, old: Cell<(u64, u64)>, /** bytes per second */ rate: Cell<(f64, f64)>, /** the best seen, slowly forgotten */ top: Cell<(f64, f64)>, fails: Cell<u32>, dialing: Cell<usize>, rtt: Cell<f64>, rest_until: Cell<u64>, rest: Cell<u64>, late: Cell<u64>, /** when something last came in from the internet */ heard: Cell<u64>, gone: Cell<bool>, pace: Pacer, hold: RefCell<Governor>, out: Window, conns: RefCell<HashMap<u64, Rc<Conn>>>, /** ping without load */ base: Cell<f64>, tick: Cell<u32> }
impl Lane {
    fn new(l: &links::Link) -> Lane { Lane { id: l.id.clone(), name: l.name.clone(), index: l.index, cost: if l.kind == "cable" || l.kind == "wifi" { 0.0 } else { 60.0 }, ip: l.ip.parse().unwrap_or(Ipv4Addr::UNSPECIFIED), down: Cell::new(0), up: Cell::new(0), old: Cell::default(), rate: Cell::default(), top: Cell::default(), fails: Cell::new(0), dialing: Cell::new(0), rtt: Cell::new(-1.0), rest_until: Cell::new(0), rest: Cell::new(4000), late: Cell::new(0), heard: Cell::new(0), gone: Cell::new(false), pace: Pacer::default(), hold: RefCell::default(), out: Window::default(), conns: RefCell::default(), base: Cell::new(-1.0), tick: Cell::new(0) } }
    /// connections that move data or have just been opened, and those being opened right now
    fn active(&self) -> usize { let t = now(); self.dialing.get() + self.conns.borrow().values().filter(|c| t - c.big.get() < 3000).count() }
    fn measure(&self, s: f64) { let ((d, u), (d0, u0), (rd, ru), (td, tu)) = ((self.down.get(), self.up.get()), self.old.get(), self.rate.get(), self.top.get()); let r = (rd * 0.4 + (d - d0) as f64 / s * 0.6, ru * 0.4 + (u - u0) as f64 / s * 0.6); self.old.set((d, u)); self.rate.set(r); let f = 1.0 - s / 1800.0; self.top.set(((td * f).max(r.0), (tu * f).max(r.1))); }
    fn rests(&self) -> bool { now() < self.rest_until.get() }
    fn works(&self, ms: f64) { if ms > 2500.0 { return self.failed(); } self.fails.set(0); self.rest.set(4000); self.rest_until.set(0); let r = self.rtt.get(); self.rtt.set(if r < 0.0 { ms } else { r * 0.8 + ms * 0.2 }); }
    /// failures of connections that were started together count once
    fn failed(&self) { let t = now(); if t - self.late.get() < 250 { return; } self.late.set(t); self.fails.set(self.fails.get() + 1); if self.fails.get() >= 2 { self.rest_until.set(t + self.rest.get()); self.rest.set((self.rest.get() * 2).min(60_000)); } }
    fn drop_all(&self) { for c in self.conns.borrow().values() { c.close(); } }
}

/// Uploads: how much may be on its way at once. Windows tells when the other side has received a piece, so the time a piece takes shows how long the modem's queue is. While it is short, allow more; when it grows past the target, allow less. (The idea of LEDBAT, RFC 6817.) Small, occasional pieces never wait here
struct WinS { size: f64, base: f64, next: f64, start: bool, base_at: u64, cut_at: u64, out: f64, last: VecDeque<f64>, wait: VecDeque<(f64, Bell)> }
struct Window(RefCell<WinS>);
impl Default for Window { fn default() -> Window { Window(RefCell::new(WinS { size: 40_000.0, base: -1.0, next: -1.0, start: true, base_at: 0, cut_at: 0, out: 0.0, last: VecDeque::new(), wait: VecDeque::new() })) } }
impl Window {
    fn delay(&self) -> f64 { let w = self.0.borrow(); if w.last.is_empty() || w.base < 0.0 { 0.0 } else { w.last.iter().copied().fold(f64::MAX, f64::min) - w.base } }
    async fn enter(&self, n: usize, first: bool) { let b = { let mut w = self.0.borrow_mut(); if first || w.wait.is_empty() && w.out < w.size { w.out += n as f64; return; } let b = Bell::default(); w.wait.push_back((n as f64, b.clone())); b }; b.wait().await }
    fn leave(&self, n: usize, ms: f64, ok: bool) {
        let mut go = vec![]; { let mut w = self.0.borrow_mut(); let n = n as f64; w.out = (w.out - n).max(0.0); let t = now(); if ok {
            if w.base < 0.0 || ms < w.base { w.base = ms; } if w.next < 0.0 || ms < w.next { w.next = ms; } if t - w.base_at > 60_000 { w.base_at = t; w.base = w.next; w.next = -1.0; } // the shortest time of the last minute or two is the line without a queue
            w.last.push_back(ms); if w.last.len() > 4 { w.last.pop_front(); } let queue = w.last.iter().copied().fold(f64::MAX, f64::min) - w.base; let target = 45.0 + w.base * 0.15; let full = !w.wait.is_empty() || w.out > w.size * 0.7;
            if w.start { if queue > target * 0.6 { w.start = false; } else if full { w.size += n; } } else if queue > target * 4.0 && (t - w.cut_at) as f64 > 400.0 + ms { w.size = (w.size * 0.6).max(6000.0); w.cut_at = t; } else { let off = ((target - queue) / target).max(-1.5); if off < 0.0 || full { w.size = (w.size + off * n * (w.size * 0.02).max(2800.0) / w.size).max(6000.0); } } w.size = w.size.min(16e6);
        } let mut room = w.size - w.out; while room > 0.0 { let Some((n, b)) = w.wait.pop_front() else { break }; w.out += n; room -= n; go.push(b); } } for b in go { b.ring(); }
    }
}
/// Downloads: finds the speed at which the provider's queue stays short. When the ping grows under our own load, the line is full: what it carried just then is its size. Send little until the queue is gone, go on just below that size, and feel upwards slowly
#[derive(Default)] struct Governor { seen: VecDeque<f64>, size: f64, next: f64, until: u64, changed: u64 }
impl Governor {
    fn see(&mut self, r: f64) { self.seen.push_back(r); if self.seen.len() > 5 { self.seen.pop_front(); } }
    fn step(&mut self, p: &Pacer, extra: f64, limit: f64, floor: f64, asked: u64) {
        let t = now(); if t < self.until { return; } if self.next > 0.0 { p.set(self.next); self.next = 0.0; self.changed = t; return; } if asked < self.changed || self.seen.is_empty() { return; } let r = p.rate(); // this ping left before the last change
        if extra > limit { let mut c = self.seen.iter().copied().fold(0.0, f64::max); if r > 0.0 { c = c.min(r); } self.size = if self.size > 0.0 && t - self.changed < 8000 { c.min(self.size).max(self.size * 0.9) } else { c }.max(floor); self.next = self.size * 0.93; p.set(self.size * 0.5); self.until = t + (extra * 1.7).clamp(300.0, 2500.0) as u64; self.changed = self.until; } else if r > 0.0 && extra < limit * 0.55 { p.set(r * if r < self.size * 0.97 { 1.03 } else { 1.012 }); }
    }
    fn idle(&mut self, p: &Pacer) { self.seen.clear(); if self.next > 0.0 && now() >= self.until { p.set(self.next); self.next = 0.0; } }
}
/// lets data through at a set speed (bytes per second, 0 = no limit). Small, occasional packets (games, key presses, page requests) don’t wait behind downloads
struct PaceS { rate: f64, tokens: f64, at: Instant, wait: VecDeque<(f64, Bell)>, running: bool }
#[derive(Clone)] struct Pacer(Rc<RefCell<PaceS>>);
impl Default for Pacer { fn default() -> Pacer { Pacer(Rc::new(RefCell::new(PaceS { rate: 0.0, tokens: 0.0, at: Instant::now(), wait: VecDeque::new(), running: false }))) } }
impl PaceS { fn fill(&mut self) { let s = self.at.elapsed().as_secs_f64(); self.at = Instant::now(); self.tokens = (self.tokens + s * self.rate).min((self.rate * 0.02).max(8000.0)); } }
impl Pacer {
    fn rate(&self) -> f64 { self.0.borrow().rate } fn set(&self, r: f64) { self.0.borrow_mut().rate = r; } fn busy(&self) -> bool { !self.0.borrow().wait.is_empty() }
    async fn take(&self, n: usize, first: bool) { let b = { let mut p = self.0.borrow_mut(); if p.rate <= 0.0 { return; } p.fill(); if first || p.wait.is_empty() && p.tokens > 0.0 { p.tokens = (p.tokens - n as f64).max(-p.rate); return; } let b = Bell::default(); p.wait.push_back((n as f64, b.clone())); if !p.running { p.running = true; let me = self.clone(); spawn(async move { me.drain().await }); } b }; b.wait().await }
    async fn drain(&self) { loop { let need = { let mut p = self.0.borrow_mut(); p.fill(); if p.rate <= 0.0 { for (_, b) in p.wait.drain(..) { b.ring(); } p.running = false; return; } if p.tokens > 0.0 { if let Some((n, b)) = p.wait.pop_front() { p.tokens -= n; b.ring(); } if p.wait.is_empty() { p.running = false; return; } continue; } -p.tokens / p.rate }; sleep(((need * 1000.0) as u64).clamp(1, 50)).await; } }
}

// ---------- what it should do, and what it says ----------
#[derive(Clone, Default, Debug)] pub struct Plan { pub mode: String, pub main: String, pub pace: bool, pub direct: bool, /** for the second one; below 0: by speed */ pub share: f64, /** Mbit/s down and up that were measured */ pub speeds: HashMap<String, (f64, f64)> }
#[derive(Clone, Default)] pub struct LaneView { pub id: String, pub down: f64, pub up: f64, pub open: usize, pub active: usize, pub rtt: i64, pub rests: bool, pub limit: f64, pub window: f64, pub queue: i64, heard: u64 }
#[derive(Clone, Default)] pub struct View { pub port: u16, pub pass: String, pub lanes: Vec<LaneView>, pub flows: usize }
struct Road { plan: RefCell<Plan>, share: Cell<(f64, f64)>, pass: String, lanes: RefCell<Vec<Rc<Lane>>>, steady: RefCell<Option<Rc<Lane>>>, steady_for: Cell<u32>, flows: RefCell<HashMap<u64, Rc<Flow>>>, id: Cell<u64>, at: Cell<u64>, swept: Cell<u64>, stats: RefCell<HashMap<String, Stat>>, main_index: Cell<u32> }
thread_local! { static R: RefCell<Option<Rc<Road>>> = const { RefCell::new(None) }; }
fn me() -> Option<Rc<Road>> { R.with(|r| r.borrow().clone()) }
struct Here { lp: Loop, port: u16, pass: String, stop: Arc<AtomicBool> }
static HERE: Mutex<Option<Here>> = Mutex::new(None);
static SEEN: Mutex<View> = Mutex::new(View { port: 0, pass: String::new(), lanes: vec![], flows: 0 });
pub fn view() -> View { SEEN.lock().unwrap().clone() }
pub fn on() -> bool { HERE.lock().unwrap().is_some() }
/// did anything come in from the internet over this connection lately?
pub fn hears(id: &str, ms: u64) -> bool { SEEN.lock().unwrap().lanes.iter().any(|l| l.id == id && l.heard > 0 && now() - l.heard < ms) }
/// starts it, or changes what it does; → (port, password)
pub fn set(p: Plan) -> io::Result<(u16, String)> {
    let mut g = HERE.lock().unwrap(); if g.is_none() {
        let l = TcpListener::bind("127.0.0.1:0")?; let port = l.local_addr()?.port(); let pass = hex(&random::<16>()); let lp = Loop::start(); let stop = Arc::new(AtomicBool::new(false)); let p2 = pass.clone();
        lp.call(move || { R.with(|r| *r.borrow_mut() = Some(Rc::new(Road { plan: RefCell::default(), share: Cell::default(), pass: p2, lanes: RefCell::default(), steady: RefCell::new(None), steady_for: Cell::new(0), flows: RefCell::default(), id: Cell::new(1), at: Cell::new(now()), swept: Cell::new(0), stats: RefCell::default(), main_index: Cell::new(0) }))); spawn(async { while me().is_some() { sleep(500).await; if let Some(r) = me() { control(&r); } } }); });
        let (lp2, s2) = (lp.clone(), stop.clone()); go(move || for c in l.incoming() { if s2.load(Relaxed) { return; } let Ok(c) = c else { super::sys::nap(50); continue }; let s = c.into_raw_socket() as usize; lp2.call(move || if let Some(r) = me() { if let Ok(k) = Sock::adopt(SOCKET(s)) { spawn(serve(r, k)); } }); }); *g = Some(Here { lp, port, pass: pass.clone(), stop }); log(format!("Shared connections: on ({})", p.mode)); let mut v = SEEN.lock().unwrap(); v.port = port; v.pass = pass;
    }
    let h = g.as_ref().unwrap(); let (l, st, main) = (links::all(), links::stats(), links::main_index()); h.lp.call(move || if let Some(r) = me() { r.share.set(if p.share < 0.0 { (0.0, 0.0) } else { ((1.0 - p.share).max(0.02), p.share.max(0.02)) }); r.refresh(l, st, main); for (id, (d, u)) in &p.speeds { if let Some(l) = r.lanes.borrow().iter().find(|l| l.id == *id) { let t = l.top.get(); l.top.set((t.0.max(d * 125_000.0), t.1.max(u * 125_000.0))); } } if !p.pace { for l in r.lanes.borrow().iter() { l.pace.set(0.0); } } *r.plan.borrow_mut() = p; }); Ok((h.port, h.pass.clone()))
}
pub fn stop() { let Some(h) = HERE.lock().unwrap().take() else { return }; h.stop.store(true, Relaxed); let _ = std::net::TcpStream::connect(("127.0.0.1", h.port)); h.lp.call(|| if let Some(r) = R.with(|r| r.borrow_mut().take()) { for l in r.lanes.borrow().iter() { l.drop_all(); } let f: Vec<Rc<Flow>> = r.flows.borrow().values().cloned().collect(); for f in f { f.end(&r, false); } }); h.lp.stop(); *SEEN.lock().unwrap() = View::default(); log("Shared connections: off"); }
/// (any thread) a card came, went, or stopped working
pub fn refresh() { let g = HERE.lock().unwrap(); if let Some(h) = g.as_ref() { let (l, st, main) = (links::all(), links::stats(), links::main_index()); h.lp.call(move || if let Some(r) = me() { r.refresh(l, st, main) }); } }

impl Road {
    fn refresh(&self, l: Vec<links::Link>, st: HashMap<String, Stat>, main: u32) {
        *self.stats.borrow_mut() = st; self.main_index.set(main); let old = self.lanes.borrow().clone(); let mut new = vec![]; for x in &old { if l.iter().any(|n| n.id == x.id && n.ip == x.ip.to_string()) { new.push(x.clone()); } else { x.gone.set(true); x.drop_all(); } } // unplugged, or it has a new address: its connections are dead
        for n in &l { if !new.iter().any(|x| x.id == n.id) { new.push(Rc::new(Lane::new(n))); } } let st = self.stats.borrow(); for x in &new { if st.get(&x.id).map_or(false, |s| !s.up) { x.drop_all(); } } *self.lanes.borrow_mut() = new; // stopped working: let the engine dial again elsewhere
    }
    // ---------- which card ----------
    fn alive(&self, l: &Lane) -> bool { !l.rests() && self.stats.borrow().get(&l.id).map_or(true, |s| s.up) }
    fn main(&self) -> Option<Rc<Lane>> { let l = self.lanes.borrow(); let p = self.plan.borrow(); l.iter().find(|x| x.id == p.main).or_else(|| l.iter().find(|x| x.index == self.main_index.get())).or(l.first()).cloned() }
    fn mode(&self, m: &str) -> bool { self.plan.borrow().mode == m }
    /// the card for calls, games and DNS: the main one, unless another one has been clearly better for a while
    fn steady(&self) -> Option<Rc<Lane>> { let main = self.main()?; if self.mode("main") { return Some(main); } let mut s = self.steady.borrow_mut(); if s.as_ref().map_or(true, |l| l.gone.get()) { *s = Some(main.clone()); } let x = s.clone()?; if self.alive(&x) { return Some(x); } Some(self.lanes.borrow().iter().find(|l| self.alive(l)).cloned().unwrap_or(main)) }
    fn score(&self, l: &Lane) -> f64 { match self.stats.borrow().get(&l.id) { Some(s) if s.ms.is_some() => l.cost + s.ms.unwrap() as f64 + (s.loss + s.refused) as f64 * 12.0 + s.jitter as f64 * 1.5 + if l.rests() { 400.0 } else { 0.0 }, _ => 1e6 } }
    fn pick_steady(&self) { if self.mode("main") || self.lanes.borrow().len() < 2 { return; } let Some(cur) = self.steady() else { return }; let best = self.lanes.borrow().iter().filter(|l| self.alive(l)).min_by(|a, b| self.score(a).total_cmp(&self.score(b))).cloned(); match best { Some(b) if !Rc::ptr_eq(&b, &cur) && self.score(&b) < self.score(&cur) * 0.65 - 15.0 => { self.steady_for.set(self.steady_for.get() + 1); if self.steady_for.get() >= 20 { *self.steady.borrow_mut() = Some(b); self.steady_for.set(0); links::news(); } } _ => self.steady_for.set(0) } } // half a second each: ten seconds in a row
    fn healthy(&self, l: &Lane) -> bool { self.alive(l) && self.stats.borrow().get(&l.id).map_or(false, |s| s.ms.is_some() && s.loss <= 4 && s.refused <= 9 && s.jitter < 80) }
    fn order(&self, kind: u8) -> Vec<Rc<Lane>> {
        let all = self.lanes.borrow().clone(); let Some(main) = self.main() else { return vec![] }; if self.mode("main") { return vec![main]; } let mut ok: Vec<Rc<Lane>> = all.iter().filter(|l| self.alive(l)).cloned().collect(); if ok.is_empty() { ok = all.clone(); } let same = |a: &Rc<Lane>, b: &Rc<Lane>| Rc::ptr_eq(a, b); let both = self.mode("both"); let st = self.steady().unwrap_or(main.clone());
        if kind == b't' || kind == b's' && !both { ok.sort_by_key(|l| !same(l, &st)); }
        else if kind == b's' { let k = |l: &Rc<Lane>| if same(l, &st) || self.healthy(l) { l.active() as f64 + 0.3 * l.conns.borrow().values().filter(|c| c.calm).count() as f64 + if same(l, &st) { 0.0 } else { 0.5 } } else { 999.0 }; ok.sort_by(|a, b| k(a).total_cmp(&k(b))); } // long answers and big uploads: the steadier card first. When it is busy, the next one takes the other card, if that is healthy too: several of them at once would only wait for each other
        else if !both || kind == b'd' && !self.plan.borrow().direct { ok.sort_by_key(|l| !same(l, &main)); }
        else { let t = |l: &Lane| if kind == b'u' { l.top.get().1 } else { l.top.get().0 }; let top = all.iter().map(|l| t(l)).fold(1.0, f64::max); let sh = self.share.get(); let size = |l: &Rc<Lane>| if sh.0 > 0.0 { if same(l, &main) { sh.0 } else { sh.1 } } else if t(l) <= 0.0 { 0.5 } else { (t(l) / top).max(0.05) }; let k = |l: &Rc<Lane>| (l.active() + 1) as f64 / size(l); ok.sort_by(|a, b| k(a).total_cmp(&k(b)).then((!same(a, &main)).cmp(&!same(b, &main)))); } // the card that is least busy for its size gets the next connection; one big download alone takes the fastest card
        for l in all { if !ok.iter().any(|x| same(x, &l)) { ok.push(l); } } ok
    }
}

// ---------- calling out ----------
#[derive(Default)] struct Tries { won: Cell<Option<u64>>, got: RefCell<Vec<(usize, io::Result<Sock>)>>, bell: Bell }
/// The first card that answers wins. When one takes long, the next is tried beside it; a slower one goes on in the background only to learn whether it works at all
async fn dial(r: &Rc<Road>, ip: IpAddr, port: u16, kind: u8) -> io::Result<(Sock, Rc<Lane>)> {
    let order = r.order(kind); if order.is_empty() { return Err(io::ErrorKind::NetworkUnreachable.into()); } let t = Rc::new(Tries::default()); let mut runs: Vec<(Rc<Lane>, u64, bool)> = vec![]; let end = now() + 12_000; let mut next = 0; let mut last = io::Error::from(io::ErrorKind::TimedOut);
    while now() < end {
        if next < order.len() { let l = order[next].clone(); next += 1; let (i, at, t2) = (runs.len(), now(), t.clone()); runs.push((l.clone(), at, true)); l.dialing.set(l.dialing.get() + 1); spawn(async move { let x = one(&l, ip, port).await; l.dialing.set(l.dialing.get().saturating_sub(1)); if t2.won.get().is_some() { if x.is_ok() { l.works((now() - at) as f64) } else { l.failed() } return; } t2.got.borrow_mut().push((i, x)); t2.bell.ring(); }); } else if !runs.iter().any(|x| x.2) { break; }
        let head = runs.last().unwrap().0.rtt.get(); let wait = if next < order.len() { (if head < 0.0 { 700.0 } else { head * 2.5 }).clamp(300.0, 1200.0) as u64 } else { end.saturating_sub(now()) }.max(1); let until = now() + wait;
        'wait: loop { let l: Vec<_> = std::mem::take(&mut *t.got.borrow_mut()); for (i, x) in l { runs[i].2 = false; let (lane, at) = (runs[i].0.clone(), runs[i].1); match x { Ok(s) => { lane.works((now() - at) as f64); t.won.set(Some(i as u64)); for (l, a, on) in &runs { if *on && *a < at { l.failed(); } } return Ok((s, lane)); } Err(e) => { last = e; lane.failed(); if next < order.len() || !runs.iter().any(|x| x.2) { break 'wait; } } } } let left = until.saturating_sub(now()); if left == 0 { break; } let _ = within(left, t.bell.wait()).await; }
    }
    t.won.set(Some(u64::MAX)); for (l, _, on) in &runs { if *on { l.failed(); } } Err(last)
}
async fn one(l: &Lane, ip: IpAddr, port: u16) -> io::Result<Sock> { let v6 = ip.is_ipv6(); let s = Sock::tcp(v6)?; s.pin(v6, l.index); s.bind(if v6 { SocketAddr::from(([0u16; 8], 0)) } else { SocketAddr::from((l.ip, 0)) })?; match within(8000, s.connect(SocketAddr::new(ip, port))).await { Some(r) => r.map(|_| s), None => Err(io::ErrorKind::TimedOut.into()) } }

// ---------- the SOCKS port ----------
async fn serve(r: Rc<Road>, s: Sock) { let _ = serve_one(&r, s).await; }
async fn serve_one(r: &Rc<Road>, s: Sock) -> io::Result<()> {
    s.opt(6, 1, 1); let mut b = [0u8; 600]; s.read(&mut b[..2]).await?; let m = b[1] as usize; s.read(&mut b[..m]).await?; if !b[..m].contains(&2) { return s.write(&[5, 255]).await; } s.write(&[5, 2]).await?; s.read(&mut b[..2]).await?; let n = b[1] as usize; s.read(&mut b[..n + 1]).await?; let kind = b[0]; let p = b[n] as usize; let mut q = [0u8; 256]; s.read(&mut q[..p]).await?; let good = n == 1 && KINDS.contains(&kind) && &q[..p] == r.pass.as_bytes(); s.write(&[1, !good as u8]).await?; if !good { return Ok(()); }
    s.read(&mut b[..4]).await?; let cmd = b[1]; let (mut ip, mut host) = (None, String::new()); match b[3] { 1 => { s.read(&mut b[..4]).await?; ip = Some(IpAddr::from(<[u8; 4]>::try_from(&b[..4]).unwrap())); } 4 => { s.read(&mut b[..16]).await?; ip = Some(IpAddr::from(<[u8; 16]>::try_from(&b[..16]).unwrap())); } _ => { s.read(&mut b[..1]).await?; let n = b[0] as usize; s.read(&mut b[..n]).await?; host = String::from_utf8_lossy(&b[..n]).into_owned(); ip = host.parse().ok(); } } s.read(&mut b[..2]).await?; let port = u16::from_be_bytes([b[0], b[1]]);
    if cmd == 3 { return datagrams(r, s).await; } if cmd != 1 { return s.write(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await; } if ip.is_none() { let l = blocking(move || super::dns::resolve(&host, 5000)).await.unwrap_or_default(); ip = l.iter().find(|x| !x.contains(':')).or(l.first()).and_then(|x| x.parse().ok()); }
    let got = match ip { Some(ip) => dial(r, ip, port, kind).await, None => Err(io::ErrorKind::NotFound.into()) }; let (o, lane) = match got { Ok(x) => x, Err(e) => return s.write(&[5, if e.kind() == io::ErrorKind::ConnectionRefused { 5 } else { 4 }, 0, 1, 0, 0, 0, 0, 0, 0]).await };
    let c = Rc::new(Conn { a: s, b: o, big: Cell::new(if kind == b's' { 0 } else { now() }), test: kind == b't', calm: kind == b's' }); let id = r.id.get(); r.id.set(id + 1); lane.conns.borrow_mut().insert(id, c.clone()); let pace = r.plan.borrow().pace && !c.test; // a speed test has to see what the line can do
    if pace { c.a.opt(SOL_SOCKET, SO_RCVBUF, 32768); c.b.opt(SOL_SOCKET, SO_SNDBUF, 0); c.b.opt(SOL_SOCKET, SO_RCVBUF, (lane.top.get().0 * 0.4).clamp(393_216.0, 8e6) as i32); } // short queues, or calls would wait behind an upload inside this PC
    if c.a.write(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.is_ok() { both(async { if pace { upload(&c, &lane).await } else { pump(&c, &lane, true).await } }, pump(&c, &lane, false)).await; } c.close(); lane.conns.borrow_mut().remove(&id); Ok(())
}
struct Moved { at: u64, n: u64 }
impl Moved { /** what this connection moved lately, in bytes; it halves every second */ fn add(&mut self, c: &Conn, n: usize) -> u64 { let t = now(); if t - self.at > 1000 { self.n >>= ((t - self.at) / 1000).min(20); self.at = t; } self.n += n as u64; if self.n > 40_000 { c.big.set(t); } self.n } }
async fn pump(c: &Conn, l: &Lane, up: bool) {
    let (from, to) = if up { (&c.a, &c.b) } else { (&c.b, &c.a) }; let mut m = Moved { at: now(), n: 0 };
    loop {
        let mut b = Buf::new(); let n = match from.recv(&mut b.b[..if up { 16384 } else { BUF }]) { Got::N(n) => n, Got::Wait => { drop(b); if !from.readable().await { return c.close(); } continue; } Got::End => break }; let sum = m.add(c, n); if up { l.up.set(l.up.get() + n as u64); } else { l.down.set(l.down.get() + n as u64); l.heard.set(now()); }
        if !up && !c.test { l.pace.take(n, sum < 24_000).await; } b.n = n; if to.send(b, false).await.is_err() { return c.close(); } // little data lately: goes first
    } if from.closed() || c.test && up { c.close() } else { to.done_sending() } // a test that is over: what is still on its way is only in the way
}
/// Uploads with a short queue. The socket has no send buffer, so a send ends when the data has arrived at the other side
async fn upload(c: &Rc<Conn>, l: &Rc<Lane>) {
    let mut m = Moved { at: now(), n: 0 }; let open = Rc::new(Cell::new(0usize)); let empty = Bell::default();
    loop {
        let mut b = Buf::new(); let most = (l.out.0.borrow().size / 4.0).clamp(1400.0, 16384.0) as usize; let n = match c.a.recv(&mut b.b[..most]) { Got::N(n) => n, Got::Wait => { drop(b); if !c.a.readable().await { return c.close(); } continue; } Got::End => break }; let sum = m.add(c, n); l.out.enter(n, sum < 24_000).await; b.n = n;
        let (c2, l2, o2, e2) = (c.clone(), l.clone(), open.clone(), empty.clone()); open.set(open.get() + 1); let at = Instant::now(); let mut send = Box::pin(async move { let ok = c2.b.send(b, true).await.is_ok(); l2.out.leave(n, at.elapsed().as_secs_f64() * 1000.0, ok); if ok { l2.up.set(l2.up.get() + n as u64); } else { c2.close(); } o2.set(o2.get() - 1); if o2.get() == 0 { e2.ring(); } });
        if !std::future::poll_fn(|x| std::task::Poll::Ready(send.as_mut().poll(x).is_ready())).await { spawn(send); } // begun right here, so the pieces leave in their order
    } while open.get() > 0 { empty.wait().await; } if c.a.closed() { c.close() } else { c.b.done_sending() }
}
use std::future::Future;

// ---------- UDP (calls, games) ----------
/// one program's UDP packets, as long as there are any
struct Flow { id: u64, ctl: Sock, inner: Sock, client: Cell<Option<SocketAddr>>, ended: Cell<bool>, last: Cell<u64>, answered: Cell<bool>, short: Cell<bool>, outs: RefCell<HashMap<(String, bool), Rc<Sock>>> }
impl Flow { /** tell: a packet that makes no sense lets the engine end its side at once. It would wait for minutes otherwise, with a port in use */ fn end(&self, r: &Road, tell: bool) { if self.ended.replace(true) { return; } if let (true, Some(a)) = (tell, self.client.get()) { self.inner.send_to(&[0], a); } self.inner.close(); for o in self.outs.borrow().values() { o.close(); } self.ctl.close(); r.flows.borrow_mut().remove(&self.id); } }
/// ports where a program asks one question and gets one answer: names, time, "who is there?"
fn one_answer(p: u16) -> bool { matches!(p, 53 | 123 | 137 | 138 | 1900 | 3702 | 5353 | 5355) }
/// packets go out on the steady card, and move to another one when that changes
async fn datagrams(r: &Rc<Road>, ctl: Sock) -> io::Result<()> {
    let inner = Sock::udp(false)?; inner.bind(SocketAddr::from(([127, 0, 0, 1], 0)))?; let p = inner.local().map_or(0, |a| a.port()); ctl.write(&[5, 0, 0, 1, 127, 0, 0, 1, (p >> 8) as u8, p as u8]).await?; let id = r.id.get(); r.id.set(id + 1); let f = Rc::new(Flow { id, ctl, inner, client: Cell::new(None), ended: Cell::new(false), last: Cell::new(now()), answered: Cell::new(false), short: Cell::new(false), outs: RefCell::default() }); r.flows.borrow_mut().insert(id, f.clone());
    { let (f, r) = (f.clone(), r.clone()); spawn(async move { f.ctl.readable().await; f.end(&r, false); }); } let mut b = small(2100);
    while !f.ended.get() {
        b.at = 0; let (b2, n, from) = match f.inner.packet(b).await { Ok(x) => x, Err(e) => { if f.ended.get() { break; } b = small(if e.raw_os_error() == Some(10040) { 9248 } else { 2100 }); sleep(1).await; continue; } }; b = b2; f.client.set(Some(from)); let d = &b.b[..n]; if n < 10 || d[2] != 0 { continue; } f.last.set(now());
        let (ip, h): (IpAddr, usize) = match d[3] { 1 => (<[u8; 4]>::try_from(&d[4..8]).unwrap().into(), 10), 4 if n > 22 => (<[u8; 16]>::try_from(&d[4..20]).unwrap().into(), 22), _ => continue }; let Some(l) = r.order(b's').into_iter().next() else { continue }; let v6 = h == 22; let port = u16::from_be_bytes([d[h - 2], d[h - 1]]); f.short.set(one_answer(port)); let key = (l.id.clone(), v6); let have = f.outs.borrow().get(&key).cloned();
        let o = match have { Some(o) => o, None => { let Ok(o) = Sock::udp(v6) else { continue }; o.pin(v6, l.index); if o.bind(if v6 { SocketAddr::from(([0u16; 8], 0)) } else { SocketAddr::from((l.ip, 0)) }).is_err() { continue; } let o = Rc::new(o); f.outs.borrow_mut().insert(key, o.clone()); spawn(back(f.clone(), o.clone(), l.clone())); o } }; l.up.set(l.up.get() + (n - h) as u64); o.send_to(&d[h..], SocketAddr::new(ip, port));
    } f.end(r, false); Ok(())
}
async fn back(f: Rc<Flow>, o: Rc<Sock>, l: Rc<Lane>) {
    let mut b = small(2100); while !f.ended.get() {
        b.at = 32; let (mut b2, n, from) = match o.packet(b).await { Ok(x) => x, Err(e) => { if f.ended.get() { return; } b = small(if e.raw_os_error() == Some(10040) { 9248 } else { 2100 }); sleep(1).await; continue; } }; l.down.set(l.down.get() + n as u64); l.heard.set(now()); f.last.set(now()); f.answered.set(true);
        let at = match from.ip() { IpAddr::V4(a) => { b2.b[26..30].copy_from_slice(&a.octets()); b2.b[22..26].copy_from_slice(&[0, 0, 0, 1]); 22 } IpAddr::V6(a) => { b2.b[14..30].copy_from_slice(&a.octets()); b2.b[10..14].copy_from_slice(&[0, 0, 0, 4]); 10 } }; b2.b[30..32].copy_from_slice(&from.port().to_be_bytes()); if let Some(c) = f.client.get() { f.inner.send_to(&b2.b[at..32 + n], c); } b = b2;
    }
}

// ---------- keeping the ping low ----------
/// twice a second: how fast each card is, and whether the ping grows because of our own traffic
fn control(r: &Rc<Road>) {
    let t = now(); let s = ((t - r.at.replace(t)) as f64 / 1000.0).max(0.05); r.pick_steady(); if t - r.swept.get() > 3000 { r.swept.set(t); *r.stats.borrow_mut() = links::stats(); let many = r.flows.borrow().len() > 800; let old: Vec<Rc<Flow>> = r.flows.borrow().values().filter(|f| t - f.last.get() > if f.short.get() { 12_000 } else if many { 20_000 } else if f.answered.get() { 150_000 } else { 60_000 }).cloned().collect(); for f in old { f.end(r, true); } } // every flow keeps ports in use, and Windows has 16 thousand of them for all programs
    let lanes = r.lanes.borrow().clone(); let pace = r.plan.borrow().pace; for l in &lanes { l.measure(s); if !pace { continue; } l.tick.set(l.tick.get() + 1); let down = l.rate.get().0 > (l.top.get().0 * 0.4).max(60_000.0) || l.pace.busy(); if down { l.hold.borrow_mut().see(l.rate.get().0); } else { l.hold.borrow_mut().idle(&l.pace); } if down || l.tick.get() % 12 == 0 || l.base.get() < 0.0 { spawn(probe(l.clone(), down)); } }
    let mut v = SEEN.lock().unwrap(); if v.port == 0 { return; } v.flows = r.flows.borrow().len(); v.lanes = lanes.iter().map(|l| LaneView { id: l.id.clone(), down: l.rate.get().0, up: l.rate.get().1, open: l.conns.borrow().len(), active: l.active(), rtt: l.rtt.get() as i64, rests: l.rests(), limit: l.pace.rate(), window: l.out.0.borrow().size, queue: l.out.delay() as i64, heard: l.heard.get() }).collect();
}
async fn probe(l: Rc<Lane>, down: bool) {
    let asked = now(); let (me, to) = (l.ip, if l.tick.get() % 2 == 0 { Ipv4Addr::new(1, 1, 1, 1) } else { Ipv4Addr::new(8, 8, 8, 8) }); let e = blocking(move || ping(me, to, 1500, 32, false, 128)).await; let ms = if e.ok { e.ms as f64 } else { 1500.0 }; let b = l.base.get(); if !down { if e.ok { l.base.set(if b < 0.0 { ms } else { (b * 1.05 + 1.0).min(ms * 0.5 + b * 0.5) }); } return; } if b < 0.0 { if e.ok { l.base.set(ms); } return; }
    l.hold.borrow_mut().step(&l.pace, ms - b - l.out.delay(), b.max(140.0), 40_000.0, asked);
}
#[allow(dead_code)] fn _u() { let _: Option<HashSet<u8>> = None; let _ = |l: &Lane| l.name.clone(); let _ = aio::sleep; }
