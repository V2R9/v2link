//! Server tests: a separate engine (xray-test.exe) with one port per server, so all of them can be measured while the VPN goes on.
use super::pipe::{Pipe, Run, Way};
use super::sys::*;
use super::{core, netstat};
use crate::logic::common::rnd;
use crate::logic::json::*;
use crate::logic::parser::Res;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::process::Child;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------- the engine ----------
static CHILD: Mutex<Option<Child>> = Mutex::new(None);
static RUN: Mutex<Option<Arc<Run>>> = Mutex::new(None);
static WARM: Mutex<Option<HashMap<u16, Receiver<Vec<Pipe>>>>> = Mutex::new(None);
/// The first port of a free block. The usual place is tried first; other programs, a second V2Link and ranges that Windows keeps for itself can be in the way
pub fn free_ports(n: usize, from: i64) -> Res<i64> { let used: Vec<u16> = netstat::listeners().into_iter().map(|x| x.0).collect(); for b in [from, from + 1000, 20840, 23840, 28840, 33840, 38840, 43840] { if (b..b + n as i64).any(|p| used.contains(&(p as u16))) { continue; } let l: Vec<TcpListener> = (b..b + n as i64).map_while(|p| TcpListener::bind(("127.0.0.1", p as u16)).ok()).collect(); if l.len() == n { return Ok(b); } } Err("No free ports for the test".into()) }
/// starts it with this configuration and waits until it listens
pub fn start(cfg: &Value, wait_port: i64) -> Res<Arc<Run>> {
    stop(); let (src, dst) = (xray(), core_dir().join("xray-test.exe")); let m = std::fs::metadata(&src).map_err(|_| "The engine is missing. Open Settings → Engine and download it.")?; let old = std::fs::metadata(&dst).ok(); if old.map_or(true, |o| o.len() != m.len() || o.modified().ok() < m.modified().ok()) { std::fs::copy(&src, &dst).map_err(|e| e.to_string())?; }
    let file = paths().run.join("bench.json"); std::fs::write(&file, cfg.to_string()).map_err(|e| e.to_string())?; let (r, w) = std::io::pipe().map_err(|e| e.to_string())?; let mut c = cmd(&dst); c.args(["run", "-c", &s(&file)]).current_dir(core_dir()).env("XRAY_LOCATION_ASSET", core_dir()).env("GOGC", "50").stdout(w.try_clone().map_err(|e| e.to_string())?).stderr(w); let child = c.spawn().map_err(|e| format!("Server test could not start: {e}"))?; drop(c); let id = child.id(); adopt(id); *CHILD.lock().unwrap() = Some(child);
    let said: Arc<Mutex<Vec<String>>> = Arc::default(); let q = said.clone(); go(move || for l in BufReader::new(r).lines() { let Ok(l) = l else { return }; let mut q = q.lock().unwrap(); if q.len() > 30 { q.remove(0); } q.push(l.trim().into()); }); let t = Instant::now(); let mut ready = false; let mut dead = false;
    while t.elapsed().as_secs() < 20 { if wait(id, 80) { dead = true; break; } if netstat::busy(wait_port as u16) { ready = true; break; } } let _ = std::fs::remove_file(&file); // it holds the keys of the servers
    if dead { nap(60); *CHILD.lock().unwrap() = None; let q = said.lock().unwrap(); let l = q.iter().rev().find(|l| !l.is_empty() && !l.starts_with("Xray ") && !l.starts_with("A unified") && !l.contains("Reading config")).cloned().unwrap_or("no output".into()); return Err(format!("Server test could not start: {l}")); } if !ready { stop(); return Err("Server test could not start: the engine took too long. Try again when the PC is less busy.".into()); }
    let run = Arc::new(Run::default()); *RUN.lock().unwrap() = Some(run.clone()); Ok(run)
}
pub fn stop() { if let Some(r) = RUN.lock().unwrap().take() { r.stop(); } *WARM.lock().unwrap() = None; if let Some(mut c) = CHILD.lock().unwrap().take() { let _ = c.kill(); let _ = c.wait(); } }

// ---------- like a call ----------
/// UDP round trips through a SOCKS port: small DNS questions to a public resolver, the same kind of traffic as voice chat and games. A first one opens the way; the others follow at a steady pace, like the packets of a call, without waiting for each other
pub fn udp_ping(run: &Run, socks: u16, count: usize, timeout: u64, gap: u64) -> Res<Value> {
    let e = |_| "Test port did not answer".to_string(); let mut t = TcpStream::connect(("127.0.0.1", socks)).map_err(e)?; let _ = t.set_read_timeout(Some(Duration::from_secs(5))); let mut b = [0u8; 600]; t.write_all(&[5, 1, 0]).map_err(e)?; t.read_exact(&mut b[..2]).map_err(e)?; t.write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]).map_err(e)?; t.read_exact(&mut b[..10]).map_err(e)?; if b[1] != 0 { return Err("This server does not carry UDP".into()); } let relay = u16::from_be_bytes([b[8], b[9]]);
    let u = UdpSocket::bind("127.0.0.1:0").map_err(e)?; u.connect(("127.0.0.1", relay)).map_err(e)?; let base = (rnd() % 60000) as u16 + 1; let zero = Instant::now(); let ms = || zero.elapsed().as_secs_f64() * 1000.0; let (mut sent, mut back): (HashMap<u16, f64>, HashMap<u16, f64>) = Default::default();
    let ask = |i: u16, sent: &mut HashMap<u16, f64>| { let mut q = vec![0, 0, 0, 1, 1, 1, 1, 1, 0, 53]; q.extend(base.wrapping_add(i).to_be_bytes()); q.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]); let n = format!("v{:06}", rnd() % 900_000 + 100_000); for l in [n.as_str(), "example", "com"] { q.push(l.len() as u8); q.extend(l.as_bytes()); } q.extend([0, 0, 1, 0, 1]); sent.insert(i, zero.elapsed().as_secs_f64() * 1000.0); let _ = u.send(&q); }; // a random name: never remembered, always answered
    let mut hear = |until: f64, sent: &HashMap<u16, f64>, back: &mut HashMap<u16, f64>| while !run.over() { let d = until - ms(); if d <= 0.0 { return; } let _ = u.set_read_timeout(Some(Duration::from_millis((d as u64).max(1)))); match u.recv(&mut b) { Ok(n) if n > 12 => { let i = u16::from_be_bytes([b[10], b[11]]).wrapping_sub(base); if let Some(t0) = sent.get(&i) { let d = ms() - t0; if d <= timeout as f64 + 1500.0 { back.entry(i).or_insert(d); } } return; } Ok(_) => {} Err(_) => if ms() < until - 2.0 { nap(5); } } };
    for i in 0..4 { ask(i, &mut sent); let end = ms() + 900.0; while back.is_empty() && ms() < end && !run.over() { hear(end, &sent, &mut back); } if !back.is_empty() || run.over() { break; } } if back.is_empty() { return Err("No UDP answers".into()); }
    const FIRST: u16 = 10; let start = ms(); for i in 0..count { ask(FIRST + i as u16, &mut sent); let next = start + (i as f64 + 1.0) * gap as f64; while ms() < next && !run.over() { hear(next, &sent, &mut back); } } let end = ms() + timeout as f64; let got = |b: &HashMap<u16, f64>| b.keys().filter(|k| **k >= FIRST).count(); while got(&back) < count && ms() < end && !run.over() { hear(end, &sent, &mut back); }
    let mut l: Vec<(u16, f64)> = back.into_iter().filter(|x| x.0 >= FIRST && x.1 <= timeout as f64).collect(); l.sort_by_key(|x| x.0); let t: Vec<f64> = l.iter().map(|x| x.1).collect(); if t.is_empty() { return Err("No UDP answers".into()); } let mut o = t.clone(); o.sort_by(f64::total_cmp); let lost = count - t.len(); Ok(json!({ "ms": o[o.len() / 2].round() as i64, "min": o[0].round() as i64, "max": o[o.len() - 1].round() as i64, "jitter": wobble(&t), "loss": (100.0 * lost as f64 / count as f64).round() as i64 }))
}
fn wobble(t: &[f64]) -> i64 { if t.len() < 2 { 0 } else { (t.windows(2).map(|w| (w[0] - w[1]).abs()).sum::<f64>() / (t.len() - 1) as f64).round() as i64 } }

// ---------- many servers together ----------
/// what is known at this moment
#[derive(Clone, Default)] pub struct Now { pub stage: String, pub done: usize, pub of: usize, pub part: f64, pub up: f64, pub down: f64, /** id, what is measured, live speed, results */ pub servers: Vec<(String, Vec<&'static str>, Option<f64>, Map<String, Value>)> }
struct One { id: String, socks: u16, pipe: Mutex<Option<Pipe>>, m: Mutex<OneS> }
#[derive(Default)] struct OneS { base: f64, live: Option<f64>, now: Vec<&'static str>, r: Map<String, Value> }
#[derive(Default)] struct Say { stage: String, of: usize, work: f64, worked: f64, slowest: f64, up: f64, down: f64 }
/// Tests many servers in steps that don’t spoil each other: everybody connects; then pings and voice packets, which are small enough for all at once; then uploads, as many together as the line can carry; then downloads
pub struct Crowd { all: Vec<One>, run: Arc<Run>, say: Mutex<Say>, done: AtomicUsize }
fn round2(v: f64) -> f64 { (v * 100.0).round() / 100.0 }
fn speed(bytes: u64, s: f64, shared: bool) -> Value { json!({ "mbps": round2(bytes as f64 * 8.0 / s.max(0.4) / 1e6), "bytes": bytes, "shared": shared }) }
/// the next piece: one that takes about two thirds of a second. took: without the round trip
fn step(piece: usize, took: f64) -> usize { (piece as f64 * (0.65 / took.max(0.05)).clamp(0.5, 4.0)).clamp(8192.0, 4194304.0) as usize }
impl Crowd {
    pub fn new(l: Vec<(String, u16)>, run: &Arc<Run>) -> Crowd { Crowd { all: l.into_iter().map(|(id, socks)| One { id, socks, pipe: Mutex::new(None), m: Mutex::default() }).collect(), run: run.clone(), say: Mutex::new(Say { work: 1.0, ..Default::default() }), done: AtomicUsize::new(0) } }
    pub fn now(&self) -> Now { let s = self.say.lock().unwrap(); Now { stage: s.stage.clone(), done: self.done.load(Relaxed), of: s.of, part: (s.worked / s.work.max(1.0)).min(1.0), up: s.up, down: s.down, servers: self.all.iter().map(|x| { let m = x.m.lock().unwrap(); (x.id.clone(), m.now.clone(), m.live, m.r.clone()) }).collect() } }
    fn begin(&self, stage: &str, of: usize) { let mut s = self.say.lock().unwrap(); s.stage = stage.into(); s.of = of; self.done.store(0, Relaxed); }
    /// does the same with each of these servers, `many` at any moment
    fn each(&self, l: &[usize], many: usize, kind: &'static str, cost: f64, f: impl Fn(&One) + Sync) {
        let next = AtomicUsize::new(0); std::thread::scope(|s| for _ in 0..many.min(l.len()) { let _ = std::thread::Builder::new().stack_size(256 << 10).spawn_scoped(s, || while !self.run.over() { let Some(i) = l.get(next.fetch_add(1, Relaxed)) else { return }; let x = &self.all[*i]; x.m.lock().unwrap().now.push(kind); f(x); { let mut m = x.m.lock().unwrap(); m.now.retain(|k| *k != kind); if kind != "voice" { m.live = None; } } self.done.fetch_add(1, Relaxed); self.say.lock().unwrap().worked += cost; }); });
    }
    pub fn run(&self, kinds: &[&str], at: usize) {
        let (voice, up, down) = (kinds.contains(&"voice"), kinds.contains(&"up"), kinds.contains(&"down")); let n = self.all.len(); let many = if at == 0 { n } else { at }.max(1); let light = many.max(n.min(8)); let every: Vec<usize> = (0..n).collect(); let per = 2.0 + voice as i32 as f64 + if up { 3.0 } else { 0.0 } + if down { 2.0 } else { 0.0 }; self.say.lock().unwrap().work = n as f64 * (2.0 + per);
        self.begin("Connecting", n); self.hellos(&every, light, 2.0, 9000); let has = |i: &usize| self.all[*i].pipe.lock().unwrap().is_some(); let (mut ok, quiet): (Vec<usize>, Vec<usize>) = every.into_iter().partition(has); { let mut s = self.say.lock().unwrap(); s.work = (n as f64 * 2.0 + ok.len() as f64 * per).max(1.0); s.worked = n as f64 * 2.0; }
        let look = |l: &[usize]| std::thread::scope(|s| { s.spawn(|| self.each(l, light, "ping", 2.0, |x| self.pings(x))); if voice { s.spawn(|| self.each(l, light, "voice", 1.0, |x| { let r = udp_ping(&self.run, x.socks, 12, 1500, (l.len() as u64 * 5).clamp(80, 300)); if !self.run.over() { let mut m = x.m.lock().unwrap(); match r { Ok(v) => { m.r.insert("voice".into(), v); } Err(e) => { m.r.insert("voiceError".into(), e.into()); } } } })); } });
        self.begin(if voice { "Ping and calls" } else { "Ping" }, ok.len() * if voice { 2 } else { 1 }); let again = !quiet.is_empty() && !ok.is_empty(); let more = (self.say.lock().unwrap().slowest * 3.0).clamp(3000.0, 9000.0) as u64; std::thread::scope(|s| { s.spawn(|| look(&ok)); if again { s.spawn(|| self.hellos(&quiet, light.min(20), 0.0, more)); } }); // nobody is called dead after one try: when everybody talks at once, somebody is overheard
        let late: Vec<usize> = quiet.into_iter().filter(has).collect(); if !late.is_empty() && !self.run.over() { self.begin("Ping and calls", late.len()); look(&late); ok.extend(late); } let base = |i: &usize| self.all[*i].m.lock().unwrap().base; ok.sort_by(|a, b| base(a).total_cmp(&base(b)));
        if up && at != 1 { // a home line has little room upwards: a few start, and what they reach together says how many fit
            self.begin("Upload", ok.len()); let mut left = ok.clone(); let mut g = many.min(8); let mut best = 0.0f64; let budget = Instant::now(); while !left.is_empty() && !self.run.over() { let rounds = (((22.0 - budget.elapsed().as_secs_f64()) / 3.6) as i64).max(1) as usize; g = g.max(left.len().div_ceil(rounds)).min(many).max(1); let part: Vec<usize> = left.drain(..g.min(left.len())).collect(); let clock = Instant::now(); let sent = AtomicI64::new(0); self.each(&part, part.len(), "up", 3.0, |x| self.up(x, clock, 2.6, &sent)); let rate = sent.load(Relaxed) as f64 / clock.elapsed().as_secs_f64().max(1.0); best = best.max(rate); self.say.lock().unwrap().up = round2(best * 8.0 / 1e6); g = ((rate / 14000.0) as usize).min(many).max(4); }
        }
        if down && at != 1 { self.begin("Download", ok.len()); let mut best = 0.0f64; for part in ok.chunks(many) { if self.run.over() { break; } let clock = Instant::now(); let all = AtomicI64::new(0); self.each(part, part.len(), "down", 2.0, |x| self.down(x, clock, 4.5, &all)); best = best.max(all.load(Relaxed) as f64 / (clock.elapsed().as_secs_f64() - 1.5).max(1.0)); self.say.lock().unwrap().down = round2(best * 8.0 / 1e6); } }
        for x in &self.all { *x.pipe.lock().unwrap() = None; }
    }
    /// Everybody opens a connection. Waiting ends when the answers dry up: three times as long as the latest one took, at least three seconds, at most nine. So a few dead servers don’t hold up the others
    fn hellos(&self, l: &[usize], many: usize, cost: f64, most: u64) {
        let clock = Instant::now(); let got = AtomicUsize::new(0); let cut: Mutex<Option<Instant>> = Mutex::new(None); let over = std::sync::atomic::AtomicBool::new(false); let quick = many >= l.len(); std::thread::scope(|s| {
            if quick && cost > 0.0 { s.spawn(|| while !over.load(Relaxed) { if cut.lock().unwrap().map_or(false, |t| Instant::now() > t) { self.run.cut(); return; } nap(40); }); }
            self.each(l, many, "ping", cost, |x| match Pipe::hello(&self.run, Way::Socks(x.socks), most) { Ok((p, ms)) => { { let mut m = x.m.lock().unwrap(); m.base = ms; m.r.shift_remove("error"); } *x.pipe.lock().unwrap() = Some(p); { let mut s = self.say.lock().unwrap(); s.slowest = s.slowest.max(ms); } if got.fetch_add(1, Relaxed) + 1 >= (l.len() / 4).max(3) { *cut.lock().unwrap() = Some(clock + Duration::from_millis((clock.elapsed().as_millis() as u64 * 3).max(3000))); } } Err(e) => if !self.run.over() { x.m.lock().unwrap().r.insert("error".into(), if e.starts_with("The server") || e.starts_with("The test") { e } else { "No answer".to_string() }.into()); } }); over.store(true, Relaxed);
        }); self.run.go_on();
    }
    /// the connection of this server, opened again if it was closed
    fn with<T>(&self, x: &One, f: impl FnOnce(&mut Pipe) -> Res<T>) -> Res<T> { let mut g = x.pipe.lock().unwrap(); if g.as_ref().map_or(true, |p| p.closed) { *g = None; *g = Some(Pipe::hello(&self.run, Way::Socks(x.socks), 9000)?.0); } f(g.as_mut().unwrap()) }
    fn pings(&self, x: &One) {
        nap(rnd() % 350); let clock = Instant::now(); let mut t: Vec<f64> = vec![]; for i in 0..6 { if self.run.over() || clock.elapsed().as_millis() > if t.is_empty() { 12_000 } else { 7000 } { break; } match self.with(x, |p| p.ping(5000)) { Ok(ms) => { t.push(ms); x.m.lock().unwrap().live = Some(t.iter().copied().fold(f64::MAX, f64::min).round()); } Err(_) => if i > 1 && t.is_empty() { break; } } } // not all in the same millisecond
        let mut m = x.m.lock().unwrap(); if t.is_empty() { if !self.run.over() { m.r.insert("error".into(), "No answer".into()); } return; } let mut o = t.clone(); o.sort_by(f64::total_cmp); m.base = o[0]; m.r.insert("ping".into(), json!({ "ms": o[0].round() as i64, "avg": o[o.len() / 2].round() as i64, "jitter": wobble(&t) }));
    }
    /// sends pieces that grow or shrink until one takes about two thirds of a second; every piece counts when its arrival is confirmed
    fn up(&self, x: &One, clock: Instant, seconds: f64, sent: &AtomicI64) {
        let base = x.m.lock().unwrap().base / 1000.0; let t = || clock.elapsed().as_secs_f64(); let (mut all, mut last, mut piece, mut tries, mut start) = (0u64, 0.0, 16384usize, 0, t()); let mut error = String::new();
        while t() < seconds && !self.run.over() && tries < 3 { let r = self.with(x, |p| { let t0 = t(); if all == 0 { start = t0; } p.post(piece, ((seconds + 3.0 - t0) * 1000.0) as u64).map(|_| t0) }); match r { Ok(t0) => { last = t(); all += piece as u64; sent.fetch_add(piece as i64, Relaxed); x.m.lock().unwrap().live = Some(round2(all as f64 * 8.0 / (last - start) / 1e6)); piece = step(piece, last - t0 - base).min(512 << 10); } Err(e) => { error = e; tries += 1; piece = 8192; } } }
        let mut m = x.m.lock().unwrap(); if all > 0 { m.r.insert("up".into(), speed(all, last - start - base, true)); } else if !self.run.over() { m.r.insert("upError".into(), if error.is_empty() || error.starts_with("Timed") { "Too slow".to_string() } else { error }.into()); }
    }
    fn down(&self, x: &One, clock: Instant, seconds: f64, sum: &AtomicI64) {
        let t = || clock.elapsed().as_secs_f64(); let (mut all, mut first) = (0u64, -1.0f64); let r = self.with(x, |p| p.get(((seconds - t()) * 1000.0).max(200.0) as u64, &mut |n| { all += n as u64; let q = t(); if first < 0.0 { first = q; } if q > 1.5 { sum.fetch_add(n as i64, Relaxed); } x.m.lock().unwrap().live = Some(round2(all as f64 * 8.0 / (q - first).max(0.5) / 1e6)); }));
        let mut m = x.m.lock().unwrap(); if all > 0 { m.r.insert("down".into(), speed(all, t() - first, true)); } else if !self.run.over() { m.r.insert("downError".into(), r.err().filter(|e| !e.starts_with("Timed")).unwrap_or("Too slow".into()).into()); }
    }
}

// ---------- one server with the whole line for itself ----------
fn heat(run: &Arc<Run>, way: Way) -> Vec<Pipe> { std::thread::scope(|s| { let t: Vec<_> = (0..4).map(|_| s.spawn(|| Pipe::hello(run, way, 9000).ok().map(|p| p.0))).collect(); t.into_iter().filter_map(|t| t.join().ok().flatten()).collect() }) }
/// the connections of the server that follows are opened meanwhile
fn prepare(run: &Arc<Run>, socks: u16) { if socks == 0 { return; } let mut g = WARM.lock().unwrap(); let m = g.get_or_insert_default(); if m.contains_key(&socks) { return; } let (t, r) = channel(); m.insert(socks, r); let run = run.clone(); go(move || { let _ = t.send(heat(&run, Way::Socks(socks))); }); }
/// Four connections, first up, then down. usual: its ping when nothing else runs; the test waits a moment until it is back there, because what the tests before have sent can still be on its way
pub fn alone(run: &Arc<Run>, way: Way, kinds: &[&str], seconds: f64, usual: f64, next: u16, live: impl Fn(&'static str, f64, f64) + Sync) -> Res<Value> {
    let ready = match way { Way::Socks(p) => WARM.lock().unwrap().as_mut().and_then(|m| m.remove(&p)), _ => None }; let mut l = ready.and_then(|r| r.recv_timeout(Duration::from_secs(10)).ok()).unwrap_or_default(); l.retain(|p| !p.closed); if l.len() < 2 { l = heat(run, way); } if l.is_empty() { return Err("No answer".into()); } let mut r = json!({});
    let mut low = f64::MAX; let w = Instant::now(); while w.elapsed().as_secs() < 5 && !run.over() { let Some(p) = l.iter_mut().find(|p| !p.closed) else { return Err("No answer".into()) }; if let Ok(t) = p.ping(4000) { low = low.min(t); if t < if usual > 0.0 { usual } else { low } * 1.4 + 40.0 { break; } nap(150); } } if low == f64::MAX { low = if usual > 0.0 { usual } else { 300.0 }; }
    if kinds.contains(&"up") {
        let clock = Instant::now(); let t = || clock.elapsed().as_secs_f64(); let sum: Mutex<(u64, f64)> = Mutex::new((0, 0.0)); if !kinds.contains(&"down") { prepare(run, next); }
        std::thread::scope(|s| for p in l.iter_mut() { let (sum, t, live) = (&sum, &t, &live); s.spawn(move || { let mut piece = 16384; while t() < seconds && !p.closed && !run.over() { let t0 = t(); if p.post(piece, ((seconds + 2.5 - t0) * 1000.0) as u64).is_err() { return; } let q = t(); let all = { let mut g = sum.lock().unwrap(); g.0 += piece as u64; g.1 = g.1.max(q); g.0 }; live("up", all as f64 * 8.0 / q / 1e6, q / seconds); piece = step(piece, q - t0 - low / 1000.0); } }); });
        let (all, last) = *sum.lock().unwrap(); if all > 0 { r.put("up", speed(all, last - low / 1000.0, false)); } else { r.put("upError", "Too slow"); }
    }
    if kinds.contains(&"down") && !run.over() {
        for p in l.iter_mut() { if p.closed { if let Ok(x) = Pipe::open(run, way, 5000) { *p = x; } } } const SKIP: f64 = 1.0; let clock = Instant::now(); let t = || clock.elapsed().as_secs_f64(); let sum: Mutex<(u64, u64, f64)> = Mutex::new((0, 0, -1.0)); // the start, while every connection still finds its speed, doesn’t count
        std::thread::scope(|s| for p in l.iter_mut() { let (sum, t, live) = (&sum, &t, &live); s.spawn(move || { let _ = p.get((seconds * 1000.0) as u64, &mut |n| { let q = t(); let mut g = sum.lock().unwrap(); if g.2 < 0.0 { g.2 = q; prepare(run, next); } g.0 += n as u64; let early = q < g.2 + SKIP; if early { g.1 += n as u64; } let v = if early { g.0 as f64 / (q - g.2).max(0.4) } else { (g.0 - g.1) as f64 / (q - g.2 - SKIP).max(0.4) }; drop(g); live("down", v * 8.0 / 1e6, q / seconds); }); }); });
        let (all, ramp, first) = *sum.lock().unwrap(); let took = t() - first.max(0.0); if all > 0 { let mut d = if took > SKIP + 1.0 && all > ramp { speed(all - ramp, took - SKIP, false) } else { speed(all, took, false) }; d.put("bytes", all); r.put("down", d); } else { r.put("downError", "Too slow"); }
    }
    r.put("ping", low.round() as i64); Ok(r)
}
#[allow(dead_code)] fn _c() { let _ = core::pid(); }
