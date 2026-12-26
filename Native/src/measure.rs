//! Testing servers: every one at the same time, who is best at what, and Auto, which picks by speed or voice.
use crate::app::{look, with, App};
use crate::engine::bench::{self, Crowd, Now};
use crate::engine::core;
use crate::engine::pipe::{Run, Way};
use crate::engine::sys::{log, nap};
use crate::flow;
use crate::logic::common::now;
use crate::logic::config;
use crate::logic::json::*;
use crate::logic::parser::Res;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// what a running test shows
#[derive(Default)] pub struct Bench { pub running: bool, pub busy: HashMap<String, Vec<&'static str>>, pub live: HashMap<String, f64>, pub part: f64, pub step: String, pub silent: usize, /** the order of the rows; it only changes when nothing is running */ pub order: Vec<String> }
const BASE: i64 = 10840;
/// servers per test engine; longer lists run in parts
const PART: usize = 60;

/// lower is better for ping and voice (what you hear is the round trip plus how much it wobbles, and lost packets hurt most), higher for speeds
pub fn val(r: &Value, k: &str) -> Option<f64> { match k { "ping" => r.b("ping").then(|| if r.has("ping.avg") { r.f("ping.avg") } else { r.f("ping.ms") }), "voice" => r.b("voice").then(|| r.f("voice.ms") + 2.0 * r.f("voice.jitter") + 15.0 * r.f("voice.loss")), k => r.b(k).then(|| r.f(&format!("{k}.mbps"))) } }
fn high(k: &str) -> bool { k == "down" || k == "up" }
fn of<'a>(res: &'a Map<String, Value>, p: &Value) -> &'a Value { static N: Value = Value::Null; res.get(p.s("id")).unwrap_or(&N) }
/// the finalists were measured alone: only their speeds are comparable
pub fn best(list: &[Value], res: &Map<String, Value>, by: &str) -> Option<usize> { let exact = list.iter().any(|p| of(res, p).b("final")); let mut l: Vec<(usize, f64)> = list.iter().enumerate().filter(|(_, p)| !high(by) || !exact || of(res, p).b("final")).filter_map(|(i, p)| val(of(res, p), by).map(|v| (i, v))).filter(|x| !(high(by) && x.1 <= 0.0)).collect(); l.sort_by(|a, b| if high(by) { b.1.total_cmp(&a.1) } else { a.1.total_cmp(&b.1) }); l.first().map(|x| x.0) }
/// A speed to rank by: exact if it was measured alone. In a crowd nobody gets more than a share, so there it only shows who is slower than the rest
fn guess(list: &[&Value], res: &Map<String, Value>, k: &'static str) -> (f64, impl Fn(&Value) -> f64) {
    let (mut alone, mut shared): (Vec<f64>, Vec<f64>) = (vec![], vec![]); for p in list { let x = of(res, p).at(k); if x.is_object() { if x.b("shared") { shared.push(x.f("mbps")) } else { alone.push(x.f("mbps")) } } } let any = !alone.is_empty(); let top = if any { &alone } else { &shared }.iter().copied().fold(0.01, f64::max); shared.sort_by(f64::total_cmp); let fair = shared.get((shared.len() as f64 * 0.75) as usize).copied().unwrap_or(0.0);
    (top, move |r: &Value| { let x = r.at(k); if !x.is_object() { return if r.b(&format!("{k}Error")) { 0.0 } else { top }; } let m = x.f("mbps"); if !x.b("shared") || !any { m } else { m.max(top * 0.6 * (m / fair).min(1.0).powi(2)) } })
}
/// Best first. A server is as good as its weakest side: 40 ms don’t help when nothing comes through, and a fast line doesn’t help a call with half a second of delay. So the sides are multiplied. Half the speed is a small step down, a tenth a big one
pub fn rank(list: &[Value], res: &Map<String, Value>) -> Vec<usize> {
    let ok: Vec<(usize, &Value)> = list.iter().enumerate().filter(|(_, p)| of(res, p).b("ping")).collect(); let l: Vec<&Value> = ok.iter().map(|x| x.1).collect(); let ((td, d), (tu, u)) = (guess(&l, res, "down"), guess(&l, res, "up")); let quick = |ms: f64| 1.0 / (1.0 + (ms / 220.0).powf(1.2)); let sp = |v: f64, top: f64| (1.0 + 9.0 * v / top).log10().max(0.05);
    let mut v: Vec<(usize, f64)> = ok.into_iter().map(|(i, p)| { let r = of(res, p); let voice = match val(r, "voice") { Some(v) => quick(v), None => if r.b("voiceError") { 0.1 } else { 1.0 } }; (i, 3.0 * quick(val(r, "ping").unwrap_or(9e9)).ln() + 4.0 * sp(d(r), td).ln() + 1.5 * sp(u(r), tu).ln() + 2.0 * voice.ln()) }).collect(); v.sort_by(|a, b| b.1.total_cmp(&a.1)); v.into_iter().map(|x| x.0).collect()
}

/// a separate engine for these servers, as long as f runs: it gets the ones that can be tested, each with its port
pub fn with_engine<T>(list: &[Value], res: &Mutex<Map<String, Value>>, f: impl FnOnce(&Arc<Run>, &[(String, u16)]) -> T) -> Res<Option<T>> {
    flow::prepare(&json!({ "auto": true, "pool": list })); let base = bench::free_ports(list.len(), BASE)?; let (cfg, ports) = look(|a| config::build_bench(&a.st, list, base, &a.options())); { let mut g = res.lock().unwrap(); for x in &ports { if x.b("error") { g.insert(x.s("id").into(), json!({ "error": x.s("error") })); } } }
    let ok: Vec<(String, u16)> = ports.iter().filter(|x| !x.b("error")).map(|x| (x.s("id").to_string(), x.i("socks") as u16)).collect(); let Some(last) = ok.last() else { return Ok(None) }; let run = bench::start(&cfg, last.1 as i64)?; let r = f(&run, &ok); bench::stop(); Ok(Some(r))
}
#[derive(Clone, Copy)] pub struct Ask { /** how many at the same time, 0 = all */ pub at: usize, /** the best so many once more, alone */ pub finals: usize, pub seconds: f64, /** written down for the page */ pub show: bool }
struct Job<'a> { list: &'a [Value], kinds: Vec<&'static str>, work: Vec<&'static str>, o: Ask, res: Mutex<Map<String, Value>>, line: Mutex<(f64, f64)>, one: bool, solo: f64 }
fn on() -> bool { look(|a| a.rt.bench.running) }
/// stops whatever is measured
pub fn stop() { with(|a| { a.rt.bench.running = false; a.rt.bench.step = "Stopping…".into(); }); bench::stop(); }
/// Tests servers through a separate engine while the VPN keeps running. Together they share the line, so `finals` of the best are measured once more, alone
pub fn run(list: &[Value], kinds: &[&'static str], o: Ask) -> Res<Map<String, Value>> {
    if with(|a| { let b = &mut a.rt.bench; if b.running { return true; } b.running = true; b.busy.clear(); b.live.clear(); b.part = 0.0; b.step = "Starting…".into(); b.silent = 0; false }) { return Err("A server test is already running".into()); }
    let work: Vec<&'static str> = ["up", "down"].into_iter().filter(|k| kinds.contains(k)).collect(); let few = list.len() <= o.finals.clamp(1, 4); let one = o.at == 1 || few; let solo = if !work.is_empty() && (one || o.finals > 0) { if one { 1.0 } else { 0.45 } } else { 0.0 }; let j = Job { list, kinds: kinds.to_vec(), work, o, res: Mutex::default(), line: Mutex::new((0.0, 0.0)), one, solo }; // a handful is quicker, and exact, one by one
    let r = j.go(few); bench::stop(); with(|a| { let b = &mut a.rt.bench; b.running = false; b.busy.clear(); b.live.clear(); }); let res = j.res.into_inner().unwrap(); r.map(|_| res)
}
impl Job<'_> {
    fn go(&self, few: bool) -> Res<()> {
        let parts = self.list.len().div_ceil(PART); for (n, part) in self.list.chunks(PART).enumerate() { if !on() { return Ok(()); } let (from, size) = (n as f64 / parts as f64, 1.0 / parts as f64);
            with_engine(part, &self.res, |run, ok| {
                let c = Crowd::new(ok.to_vec(), run); let over = AtomicBool::new(false); let kinds: Vec<&str> = self.kinds.to_vec(); std::thread::scope(|s| { s.spawn(|| while !over.load(Relaxed) { nap(300); if !over.load(Relaxed) { self.take(c.now(), from, size); } }); c.run(&kinds, if few { 1 } else { self.o.at }); over.store(true, Relaxed); }); self.take(c.now(), from, size);
                if self.one && !self.work.is_empty() { let up: Vec<&(String, u16)> = ok.iter().filter(|x| self.res.lock().unwrap().get(&x.0).map_or(false, |r| r.b("ping"))).collect(); for (i, x) in up.iter().enumerate() { if !on() { break; } self.alone(run, x, i, up.len(), (n as f64 + 0.15) / parts as f64, 0.85 / parts as f64, up.get(i + 1).map_or(0, |x| x.1)); } }
            })?;
        } if !self.work.is_empty() && self.o.finals > 0 && !self.one && on() { self.again()?; } Ok(())
    }
    /// what the crowd knows now, for the page
    fn take(&self, c: Now, from: f64, size: f64) {
        { let mut g = self.res.lock().unwrap(); for (id, _, _, r) in &c.servers { let x = g.entry(id.clone()).or_insert(json!({})); for (k, v) in r { x.put(k, v.clone()); } if x.b("ping") { x.del("error"); } } let mut l = self.line.lock().unwrap(); l.0 = l.0.max(c.up); l.1 = l.1.max(c.down); }
        with(|a| { self.show(a); let b = &mut a.rt.bench; b.busy = c.servers.iter().filter(|x| !x.1.is_empty()).map(|x| (x.0.clone(), x.1.clone())).collect(); b.live = c.servers.iter().filter_map(|x| x.2.map(|v| (x.0.clone(), v))).collect(); b.part = from + size * if self.one && !self.work.is_empty() { 0.15 } else { 1.0 - self.solo } * c.part; if b.running { b.step = if c.of > 0 { format!("{}: {} of {}", c.stage, c.done.min(c.of), c.of) } else { format!("{}…", c.stage) }; } });
    }
    fn show(&self, a: &mut App) { if !self.o.show { return; } let g = self.res.lock().unwrap(); if !a.st.at("bench.res").is_object() { a.st.put("bench.res", json!({})); } let m = a.st.slot("bench.res").as_object_mut().unwrap(); for (k, v) in g.iter() { m.insert(k.clone(), v.clone()); } }
    fn alone(&self, run: &Arc<Run>, x: &(String, u16), i: usize, n: usize, from: f64, size: f64, next: u16) {
        let id = &x.0; let name = self.list.iter().find(|p| p.s("id") == id).map_or(String::new(), |p| p.s("name").to_string()); let first = self.work[0]; with(|a| { let b = &mut a.rt.bench; b.busy = [(id.clone(), vec![first])].into(); b.live.clear(); if b.running { b.step = format!("{}{name} ({} of {n})", if self.one { "" } else { "The best ones again, alone: " }, i + 1); } }); let usual = self.res.lock().unwrap().get(id).map_or(0.0, |r| r.f("ping.ms")); let t = AtomicI64::new(0);
        let r = bench::alone(run, Way::Socks(x.1), &self.work, self.o.seconds, usual, next, |k, v, _| { let q = now(); if q - t.load(Relaxed) < 250 { return; } t.store(q, Relaxed); with(|a| { let b = &mut a.rt.bench; b.busy.insert(id.clone(), vec![k]); b.live.insert(id.clone(), v); }); }); let mut good = false;
        { let mut g = self.res.lock().unwrap(); let q = g.entry(id.clone()).or_insert(json!({})); for k in &self.work { let e = format!("{k}Error"); match &r { Ok(a) if a.b(k) => { let mut v = a.at(k).clone(); v.put("bytes", v.i("bytes") + q.i(&format!("{k}.bytes"))); q.put(k, v); q.del(&e); good = true; } _ => if !q.b(k) && !run.over() { q.put(&e, match &r { Ok(a) => a.s(&e).to_string(), Err(e) => e.clone() }); } } } if good { q.put("final", true); } }
        with(|a| { self.show(a); let b = &mut a.rt.bench; if good { b.silent = 0 } else { b.silent += 1 } b.busy.clear(); b.live.clear(); b.part = from + size * (i + 1) as f64 / n as f64; });
    }
    /// The best so far, alone: at least three; more of them while none reaches what all together got out of the line. With an engine of its own: some servers carry many streams over one connection, and there the last ones would wait behind what is left of the crowd's downloads
    fn again(&self) -> Res<()> {
        let pick: Vec<Value> = rank(self.list, &self.res.lock().unwrap()).into_iter().take(self.o.finals * 2).map(|i| self.list[i].clone()).collect(); with(|a| { let b = &mut a.rt.bench; b.busy.clear(); if b.running { b.step = "Getting ready to measure the best ones alone…".into(); } }); if pick.is_empty() { return Ok(()); }
        with_engine(&pick, &self.res, |run, ok| {
            let full = |i: usize, part: f64| self.work.iter().all(|k| { let g = self.res.lock().unwrap(); let m = ok[..i].iter().filter_map(|x| g.get(&x.0)).filter(|r| r.b(k) && !r.b(&format!("{k}.shared"))).map(|r| r.f(&format!("{k}.mbps"))).fold(0.0, f64::max); let l = self.line.lock().unwrap(); m >= part * if *k == "up" { l.0 } else { l.1 } });
            let mut i = 0; while i < ok.len() && on() && look(|a| a.rt.bench.silent) < 2 && !(i >= 3 && full(i, 0.85)) && !(i >= self.o.finals && full(i, 0.5)) { self.alone(run, &ok[i], i, (i + 1).max(ok.len().min(self.o.finals)), 1.0 - self.solo, self.solo, ok.get(i + 1).map_or(0, |x| x.1)); i += 1; }
        }).map(|_| ())
    }
}

// ---------- Auto: by speed or voice, looked at again every few minutes ----------
pub fn mbps(v: f64) -> String { if v >= 100.0 { format!("{v:.0}") } else if v >= 1.0 { format!("{v:.1}") } else { format!("{v:.2}") } }
/// points Auto (and the server in front, with two of them) at this one
pub fn point(a: &App, tag: &str) -> Vec<(i64, String, String)> { let api = a.api_port(); let mut l = vec![(api, "best".to_string(), tag.to_string())]; if a.rt.run_cfg.as_ref().map_or(false, |c| c.a("routing.balancers").iter().any(|b| b.s("tag") == "s.best")) { l.push((api, "s.best".into(), format!("s.{tag}"))); } l }
pub fn auto_tick() {
    let Some((pool, by, up)) = with(|a| {
        let r = &a.rt; if !r.connected || r.busy || r.bench.running || r.tuning { return None; } let s = a.s(); let by = s.s("autoBy").to_string(); let pool = if a.st.s("activeId") == "auto" && !by.is_empty() && by != "ping" { r.conn_pool.clone().filter(|p| p.len() > 1) } else { None }; let up = if s.s("udpServer") == "auto" && r.udp_pool.len() > 1 { r.udp_pool.clone() } else { vec![] }; if pool.is_none() && up.is_empty() { return None; }
        let every = s.i("autoEvery").max(if s.i("autoEvery") == 0 { 5 } else { 1 }) * 60_000; let t = now(); if if r.bench_at > 0 { t - r.bench_at < every } else { t - r.since < 15_000 } { return None; } if r.bench_at > 0 && r.playing { return None; } a.rt.bench_at = t; Some((pool, by, up)) // the first look once the connection has settled; a speed test would be felt in a game
    }) else { return };
    let mut list: Vec<Value> = pool.clone().unwrap_or_default(); for p in &up { if !list.iter().any(|x| x.s("id") == p.s("id")) { list.push(p.clone()); } } let mut kinds: Vec<&'static str> = vec!["ping"]; if pool.is_some() { kinds.push(match by.as_str() { "up" => "up", "voice" => "voice", _ => "down" }); } if !up.is_empty() && !kinds.contains(&"voice") { kinds.push("voice"); }
    let res = match run(&list, &kinds, Ask { at: 0, finals: 3, seconds: 2.5, show: false }) { Ok(r) => r, Err(e) => return log(format!("[Auto] {e}")) }; let same = look(|a| a.rt.connected && a.rt.udp_pool.len() == up.len().max(a.rt.udp_pool.len().min(up.len())) && (pool.is_none() || a.rt.conn_pool.as_ref().map(|p| p.len()) == pool.as_ref().map(|p| p.len()))); if !same { return; } // reconnected meanwhile: the next look uses what runs then
    if let Some(pool) = pool { if let Some(i) = best(&pool, &res, &by) { let r = of(&res, &pool[i]); let text = if by == "voice" { format!("voice {} ms", r.i("voice.ms")) } else { format!("{} Mbps {}", mbps(r.f(&format!("{by}.mbps"))), if by == "up" { "upload" } else { "download" }) }; let tag = format!("auto-{i}"); let l = look(|a| if a.rt.auto_pick.as_deref() == Some(tag.as_str()) { vec![] } else { point(a, &tag) }); if l.iter().all(|(p, b, t)| core::balancer(*p, b, t).map_err(|e| log(format!("[Auto] {e}"))).is_ok()) { with(|a| { a.rt.auto_pick = Some(tag); a.rt.auto_now = Some((pool[i].s("name").into(), text)); }); } } }
    if !up.is_empty() { if let Some(i) = best(&up, &res, "voice") { let tag = format!("udp-{i}"); let ms = of(&res, &up[i]).i("voice.ms"); let (api, same) = look(|a| (a.api_port(), a.rt.voice_pick.as_deref() == Some(tag.as_str()))); if same || core::balancer(api, "voice", &tag).is_ok() { with(|a| { a.rt.voice_pick = Some(tag); a.rt.voice_now = format!("Using {} · voice {ms} ms", up[i].s("name")); }); } } }
}
