//! V2Link's own network between friends (what Radmin VPN and Hamachi do). Everyone gets an address 10.66.x.y and a network card; games see
//! the others as if they were on the same LAN.
//!
//! How members find each other: encrypted notes on public meeting servers (meet.rs). How they connect: every member opens a UDP port straight
//! to the internet and a second one through their VPN server. Each side tries every address of the other one at the same time (that opens home
//! routers), and the path with the lowest ping carries the traffic. When both routers are too strict, the VPN server's address still works, and
//! after that another member passes it on. The same on the wire as V2Link 1.x.
use super::meet::Meeting;
use super::seal::{self, Aead, Pair, Session, OVER};
use super::sys::{cmd, go, is_admin, log, nap, run, VERSION};
use super::tls::random;
use super::wintun::Wintun;
use super::{core, friends, lan, links, timer};
use crate::logic::common::{ip4, rnd};
use crate::logic::json::*;
use crate::logic::parser::Res;
use crate::logic::text::{b64bytes, b64encode};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, TcpStream, ToSocketAddrs, UdpSocket};
use std::os::windows::io::AsRawSocket;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinSock::{setsockopt, WSAIoctl, SOCKET, SOL_SOCKET, SO_RCVBUF, SO_SNDBUF};

const DATA: u8 = 0; const PING: u8 = 1; const PONG: u8 = 2; const NOTE: u8 = 3; const PASS_ON: u8 = 4; const PASSED: u8 = 5; const ACK: u8 = 6;
/// free space in front of a packet, for the header of the way through the VPN
const ROOM: usize = 10;
pub const SERVERS: [&str; 3] = ["broker.emqx.io:8883", "broker.hivemq.com:8883", "test.mosquitto.org:8886"];
const STUN: [&str; 3] = ["stun.cloudflare.com:3478", "stun.l.google.com:19302", "stun.sipgate.net:3478"];
const NEVER: i64 = -1_000_000; const NONE: usize = 9; const HOME: u32 = 0x0A42; const ALL: u32 = 0x0A42_FFFF;
pub const CARD: &str = "V2Link Network"; const CARD_ID: u128 = 0x7b1a5f0e_52c4_4d36_9d0c_56324c696e6b;

#[derive(Clone, Default)] pub struct Opt { pub nick: String, pub port: u16, pub mtu: u32, /** auto, direct or vpn (hides this PC's address) */ pub path: String, pub relay: bool, pub upnp: bool, pub files: bool, pub rdp: bool, pub priority: bool, pub presence: bool, pub servers: Vec<String>, pub blocked: HashSet<String>, /** false: only for tests */ pub card: bool }
#[derive(Clone, Default, Debug)] pub struct Member { pub id: String, pub nick: String, pub ip: String, pub online: bool, pub ping: i64, pub jitter: i64, pub loss: i64, pub twice: bool, /** lan, direct, vpn or relay */ pub path: &'static str, pub via: String, pub rx: u64, pub tx: u64, pub game: String, pub blocked: bool, pub seconds: i64, pub trying: bool }
#[derive(Clone, Default)] pub struct View { pub on: bool, pub ip: String, pub card: bool, pub error: String, /** public, open, strict, unknown or off */ pub nat: &'static str, pub vpn: bool, pub meeting: usize, pub nets: Vec<(String, Vec<Member>)> }

fn clock() -> f64 { static T: OnceLock<Instant> = OnceLock::new(); T.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0 }
fn now() -> i64 { clock() as i64 }
pub fn text(ip: u32) -> String { Ipv4Addr::from(ip).to_string() }
fn be(b: &[u8], i: usize) -> u32 { u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) }
fn id8(id: &str) -> [u8; 8] { u64::from_str_radix(id, 16).unwrap_or(0).to_be_bytes() }
fn cut(s: &str, n: usize) -> String { s.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(n).collect() }
fn private(a: IpAddr) -> bool { matches!(a, IpAddr::V4(a) if a.is_private() || a.is_loopback() || a.is_link_local()) }
fn same_home(a: IpAddr, local: &str) -> bool { match (a, local.parse::<Ipv4Addr>()) { (IpAddr::V4(a), Ok(b)) => { let (x, y) = (a.octets(), b.octets()); x[0] == y[0] && x[1] == y[1] && (x[0] != 192 || x[2] == y[2]) } _ => false } }

// ---------- networks, members, paths ----------
struct Net { no: u32, key: String, topic: String, secret: [u8; 32], signal: Aead, once: Pair, next_hello: i64, last_hello: i64, ask: bool }
#[derive(Clone, Copy, PartialEq)] struct Spot { kind: u8, at: SocketAddr }
struct Letter { id: u32, parts: Vec<Vec<u8>>, ok: Vec<bool>, tries: i32, next: i64 }
struct Link { net: u32, id: String, nick: String, ver: String, game: String, ip: u32, once: Vec<u8>, s: Option<Session>, spots: Vec<Spot>, ways: Vec<Way>, best: u32, rx: u64, tx: u64, last_rx: i64, last_note: i64, burst: i64, next_info: i64, since: i64, online: bool, reach: HashMap<String, i64>, out: Vec<Letter>, parts: HashMap<u32, Vec<Option<Vec<u8>>>>, done: VecDeque<u32> }
impl Link {
    fn new(net: u32, id: &str) -> Link { Link { net, id: id.into(), nick: String::new(), ver: String::new(), game: String::new(), ip: 0, once: vec![], s: None, spots: vec![], ways: vec![], best: 0, rx: 0, tx: 0, last_rx: NEVER, last_note: 0, burst: 0, next_info: 0, since: 0, online: false, reach: HashMap::new(), out: vec![], parts: HashMap::new(), done: VecDeque::new() } }
    fn best_at(&self) -> Option<usize> { if self.best == 0 { None } else { self.ways.iter().position(|w| w.id == self.best) } }
    fn best(&self) -> Option<&Way> { self.best_at().map(|i| &self.ways[i]) }
    fn straight(&self) -> bool { self.best().map_or(false, |w| w.relay.is_empty()) }
}
/// One possible path to a member: one of our ports and one of their addresses, or another member who passes it on.
struct Way { id: u32, gate: usize, at: SocketAddr, relay: String, kind: &'static str, rtt: f64, jitter: f64, last_rx: i64, next_ping: i64, seq: u32, seqs: [u32; 32], sent: [f64; 32], ok: u32, lossy: bool, next_loss: i64 }
impl Way {
    fn sent(&mut self) -> u32 { self.seq += 1; let i = (self.seq % 32) as usize; self.seqs[i] = self.seq; self.sent[i] = clock(); self.ok &= !(1 << i); self.seq }
    fn got(&mut self, s: u32) { let i = (s % 32) as usize; if self.seqs[i] != s || s == 0 || self.ok & 1 << i != 0 { return; } self.ok |= 1 << i; let ms = (clock() - self.sent[i]).max(0.1); if self.rtt < 0.0 { self.rtt = ms; for k in 0..32 { if k != i { self.seqs[k] = 0; } } } else { self.jitter += ((ms - self.rtt).abs() - self.jitter) / 6.0; self.rtt += (ms - self.rtt) / if ms < self.rtt { 3.0 } else { 6.0 }; } } // pings from before the path opened don’t count as lost
    fn loss(&self) -> i64 { let t = clock(); let (mut n, mut lost) = (0, 0); for i in 0..32 { let d = t - self.sent[i]; if self.seqs[i] != 0 && d > 1500.0 && d < 90_000.0 { n += 1; if self.ok & 1 << i == 0 { lost += 1; } } } if n < 4 { 0 } else { 100 * lost / n } }
    fn alive(&self, t: i64) -> bool { t - self.last_rx < 7000 && self.rtt >= 0.0 }
    fn score(&self) -> f64 { self.rtt + self.jitter / 2.0 + match self.kind { "relay" => 20.0, "vpn" => 6.0, _ => 0.0 } }
}
struct Engine { no: u32, opt: Opt, id: String, ip: u32, me: Pair, game: String, nets: Vec<Net>, links: Vec<Link>, by: HashMap<u32, usize>, route: Vec<(u32, usize)>, gates: [Option<Arc<Gate>>; 3], servers: Vec<Arc<Meeting>>, tun: Option<Arc<Wintun>>, error: String, t_gates: i64, t_stun: i64, t_route: i64, turn: usize, port: u16, upnp: u16, fast: bool }

static E: Mutex<Option<Box<Engine>>> = Mutex::new(None); static KICK: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new()); static COUNT: AtomicU32 = AtomicU32::new(1);
static SOCKS: AtomicI64 = AtomicI64::new(0); static HTTP: AtomicI64 = AtomicI64::new(0);
fn count() -> u32 { COUNT.fetch_add(1, Relaxed) }
/// V2Link's own ports that always go through the VPN; 0 while it is off
fn vpn_socks() -> i64 { if core::running() { SOCKS.load(Relaxed) } else { 0 } }
pub fn vpn_http() -> i64 { if core::running() && look(|e| e.opt.path != "direct") == Some(true) { HTTP.load(Relaxed) } else { 0 } }
pub fn vpn_ports(socks: i64, http: i64) { SOCKS.store(socks, Relaxed); HTTP.store(http, Relaxed); }

/// what has to happen once the engine is free again
#[derive(Default)] struct Out { send: Vec<(Arc<Gate>, SocketAddr, Vec<u8>, bool)>, msgs: Vec<(Peer, Value)>, jobs: Vec<Box<dyn FnOnce() + Send>>, news: bool }
/// a member, as others see them
#[derive(Clone, Default)] pub struct Peer { pub net: String, pub id: String, pub nick: String, pub ip: u32, pub online: bool }
impl Out {
    fn job(&mut self, f: impl FnOnce() + Send + 'static) { self.jobs.push(Box::new(f)); }
    fn go(self) { for (g, to, b, twice) in self.send { g.send(to, &b); if twice { again(g, to, b); } } for j in self.jobs { j(); } for (p, v) in self.msgs { friends::message(p, v); } if self.news { news(); } }
}
fn on<T>(f: impl FnOnce(&mut Engine, &mut Out) -> T) -> Option<T> { let mut o = Out::default(); let r = f(E.lock().unwrap_or_else(|e| e.into_inner()).as_deref_mut()?, &mut o); o.go(); Some(r) }
fn look<T>(f: impl FnOnce(&Engine) -> T) -> Option<T> { E.lock().unwrap_or_else(|e| e.into_inner()).as_deref().map(f) }
fn news() { timer::later("mesh-news", 250, crate::pages::lan::news); }
fn kick() { *KICK.0.lock().unwrap() = true; KICK.1.notify_all(); }

// ---------- on, off, changes ----------
pub fn running() -> bool { E.lock().unwrap_or_else(|e| e.into_inner()).is_some() }
pub fn start(me: Pair, ip: Option<u32>, opt: Opt) {
    let id = seal::id_of(&me.public); let no = count(); let ip = ip.filter(|i| i >> 16 == HOME).unwrap_or_else(|| address(&id, 0)); let card = opt.card;
    *E.lock().unwrap() = Some(Box::new(Engine { no, port: opt.port, opt, id, ip, me, game: String::new(), nets: vec![], links: vec![], by: HashMap::new(), route: vec![], gates: [None, None, None], servers: vec![], tun: None, error: String::new(), t_gates: 0, t_stun: 0, t_route: 0, turn: 0, upnp: 0, fast: false }));
    meet(); go(move || beat(no)); if card { go(card_up); }
}
fn beat(no: u32) { loop { let ms = tick(); let g = KICK.0.lock().unwrap(); let mut g = KICK.1.wait_timeout_while(g, Duration::from_millis(ms), |k| !*k).unwrap().0; *g = false; drop(g); if look(|e| e.no) != Some(no) { return; } } }
pub fn apply(new: Opt) {
    let Some((old, new)) = on(|e, _| { let old = std::mem::replace(&mut e.opt, new); let n = e.opt.clone(); if old.path != n.path || old.port != n.port { e.port = n.port; e.t_gates = 0; } for l in &mut e.links { l.next_info = 0; } (old, n) }) else { return };
    if old.path != new.path || old.port != new.port { for i in 0..3 { close_gate(i); } } if old.servers != new.servers { meet(); } if old.mtu != new.mtu || old.priority != new.priority { go(shape); } kick();
}
/// the networks to be in: (key, name, password)
pub fn set_nets(want: Vec<(String, String, String)>) {
    let gone = on(|e, o| { let l: Vec<u32> = e.nets.iter().filter(|n| !want.iter().any(|w| w.0 == n.key)).map(|n| n.no).collect(); for n in &l { e.bye(*n, o, false); } l }).unwrap_or_default();
    on(|e, o| { if !gone.is_empty() { e.nets.retain(|n| !gone.contains(&n.no)); e.links.retain(|l| !gone.contains(&l.net)); e.by = e.links.iter().enumerate().filter_map(|(i, l)| l.s.as_ref().map(|s| (s.rx_index, i))).collect(); e.route.clear(); } e.t_route = 0; o.news = true; });
    for (key, name, pass) in want {
        if look(|e| e.nets.iter().any(|n| n.key == key)) != Some(false) { continue; } let r = (|| -> Res<Net> { let s = seal::password(&name, &pass)?; let room = super::tls::hex(&seal::key(&s, "room")[..16]); Ok(Net { no: count(), key: key.clone(), topic: format!("v2link/n1/{room}"), secret: seal::key(&s, "traffic"), signal: Aead::new(&seal::key(&s, "notes"))?, once: Pair::new()?, next_hello: now() + 300, last_hello: -100_000, ask: true }) })();
        match r { Ok(n) => { let topic = n.topic.clone(); on(|e, o| { if !e.nets.iter().any(|x| x.key == n.key) { for m in e.servers.iter().filter(|m| m.connected()) { let (m, t) = (m.clone(), topic.clone()); o.job(move || go(move || m.subscribe(&t))); } e.nets.push(n); } o.news = true; }); } Err(e) => log(format!("[LAN] {e}")) }
    } kick();
}
fn meet() {
    let Some((old, list)) = on(|e, _| (std::mem::take(&mut e.servers), e.opt.servers.clone())) else { return }; for m in old { m.stop(); } let list: Vec<String> = if list.is_empty() { SERVERS.iter().map(|s| s.to_string()).collect() } else { list };
    let new: Vec<Arc<Meeting>> = list.iter().take(5).filter_map(|a| { let m = Meeting::new(a); if m.is_none() { log(format!("LAN: \"{a}\" is not a meeting server address")); } m }).collect(); if on(|e, _| e.servers = new.clone()).is_some() { for m in new { m.start(); } }
}
/// (a meeting server is there)
pub fn met() { on(|e, o| { let t = now(); for n in &mut e.nets { n.next_hello = n.next_hello.min(t + 200); n.ask = true; } o.news = true; }); kick(); }
pub fn rooms() -> Vec<String> { look(|e| e.nets.iter().map(|n| n.topic.clone()).collect()).unwrap_or_default() }
pub fn stop() {
    let left = on(|e, o| { let n: Vec<u32> = e.nets.iter().map(|n| n.no).collect(); n.into_iter().map(|n| e.bye(n, o, true)).flatten().collect::<Vec<_>>() }).unwrap_or_default();
    let (t, r) = std::sync::mpsc::channel::<()>(); for (m, topic, note) in left { let t = t.clone(); go(move || { m.publish(&topic, &note); let _ = t.send(()); }); } drop(t); let w = Instant::now(); while w.elapsed().as_millis() < 700 && r.recv_timeout(Duration::from_millis(700)).is_ok() {}
    let Some(mut e) = E.lock().unwrap().take() else { return }; kick(); for m in e.servers.drain(..) { m.stop(); } for g in e.gates.iter_mut() { if let Some(g) = g.take() { g.close(); } } if let Some(t) = e.tun.take() { t.close(); } if e.upnp > 0 { let p = e.upnp; go(move || { let _ = lan::upnp(p, false, "UDP"); }); } if e.opt.card && is_admin() { fire_rule(false); }
}
pub fn fast(v: bool) { on(|e, _| e.fast = v); }
/// friends see what you are playing (can be turned off)
pub fn playing(g: &str) { on(|e, o| { if e.game != g { e.game = g.into(); e.hello(0, o); } }); kick(); }

// ---------- the virtual card ----------
fn card_up() {
    if !is_admin() { on(|e, o| { e.error = "admin".into(); o.news = true; }); return; }
    match Wintun::new(CARD, CARD_ID, from_card) { Err(x) => { log(format!("[LAN] {x}")); on(|e, o| { e.error = x; o.news = true; }); }
        Ok(t) => { let k = t.clone(); if on(|e, o| { e.tun = Some(k); e.error.clear(); o.news = true; }).is_none() { t.close(); return; } shape(); numbered(); fire_rule(true); log("LAN network card ready"); } }
}
fn numbered() { if let Some((Some(t), ip)) = look(|e| (e.tun.clone(), e.ip)) { if let Err(x) = t.address(ip.into(), 16) { log(format!("[LAN] {x}")); on(|e, o| { e.error = x; o.news = true; }); } } }
fn shape() { if let Some((Some(t), m, n)) = look(|e| (e.tun.clone(), if e.opt.priority { 1 } else { 500 }, e.opt.mtu.clamp(576, 1420))) { t.shape(m, n); } }
fn fire_rule(on: bool) { let f = |a: &str| { let mut c = cmd("netsh.exe"); c.args(["advfirewall", "firewall"]).args(a.split(' ')); c.arg("name=V2Link Network"); c }; let _ = run(f("delete rule"), 8000); if on { let mut c = f("add rule"); c.args(["dir=in", "action=allow", "remoteip=10.66.0.0/16", "localip=10.66.0.0/16", "profile=any", "enable=yes"]); let _ = run(c, 8000); } }
pub fn has_card() -> bool { look(|e| e.tun.is_some()).unwrap_or(false) }
fn address(id: &str, n: i32) -> u32 { let h = seal::hmac(id.as_bytes(), &[&n.to_le_bytes()]); HOME << 16 | (1 + h[0] as u32 % 254) << 8 | (1 + h[1] as u32 % 254) }
/// (the card's thread) Windows sends this packet
fn from_card(b: &[u8]) {
    if b.len() < 20 || b[0] >> 4 != 4 { return; } let to = be(b, 16); let all = to == u32::MAX || to == ALL || to >> 28 == 14;
    on(|e, o| { if all { if b[9] == 2 || e.chatter(b) { return; } for i in 0..e.route.len() { let l = e.route[i].1; e.carry(l, b, o); } } else if let Some(l) = e.route.iter().find(|r| r.0 == to).map(|r| r.1) { e.carry(l, b, o); } });
}

impl Engine {
    fn find(&self, net: u32, id: &str) -> Option<usize> { self.links.iter().position(|l| l.net == net && l.id == id) }
    fn net(&mut self, no: u32) -> &mut Net { self.nets.iter_mut().find(|n| n.no == no).expect("net") }
    fn carry(&mut self, l: usize, b: &[u8], o: &mut Out) { if self.opt.blocked.contains(&self.links[l].id) { return; } if let Some(w) = self.links[l].best_at() { self.links[l].tx += b.len() as u64; self.send(l, w, DATA, &[b], o); } }
    /// Windows' own announcements (printers, media players, computer names) are not for friends, unless files are shared
    fn chatter(&self, b: &[u8]) -> bool { if self.opt.files || b[9] != 17 { return false; } let h = (b[0] & 15) as usize * 4; if b.len() < h + 8 { return true; } matches!((b[h + 2] as u16) << 8 | b[h + 3] as u16, 1900 | 5353 | 5355 | 3702 | 137 | 138) }
    /// what members may reach on this PC: games and programs yes, Windows' file sharing and remote control only when allowed
    fn welcome(&self, from: u32, b: &[u8]) -> bool {
        if b.len() < 20 || b[0] >> 4 != 4 || be(b, 12) != from { return false; } let to = be(b, 16); if to != self.ip && to != u32::MAX && to != ALL && to >> 28 != 14 { return false; } // nobody can pretend to be somebody else
        let h = (b[0] & 15) as usize * 4; let kind = b[9]; let start = b[6] & 0x1F == 0 && b[7] == 0; if !start || b.len() < h + 4 || kind != 6 && kind != 17 { return true; } let port = (b[h + 2] as u16) << 8 | b[h + 3] as u16; if kind == 6 && b.len() >= h + 14 && b[h + 13] & 0x12 != 2 { return true; } // part of a connection that this PC allowed or opened
        match port { 135 | 5985 | 5986 => false, 137 | 138 | 139 | 445 => self.opt.files, 3389 => self.opt.rdp, p => !(10808..=10830).contains(&p) }
    }

    // ---------- finding each other ----------
    fn hello(&mut self, ms: i64, _o: &mut Out) { let t = now() + ms; for n in &mut self.nets { n.next_hello = n.next_hello.min(t); } for l in &mut self.links { l.next_info = l.next_info.min(t); } }
    fn spots(&self) -> Vec<Value> {
        let mut l = vec![]; if let Some(g) = &self.gates[0] { l.push(json!(["l", g.local, g.port])); let s = g.st.lock().unwrap(); if let Some(p) = s.seen { l.push(json!(["d", p.ip().to_string(), p.port()])); if s.router > 0 && s.router != p.port() { l.push(json!(["d", p.ip().to_string(), s.router])); } } }
        if let Some(g) = &self.gates[1] { l.push(json!(["6", g.local, g.port])); } if let Some(p) = self.gates[2].as_ref().and_then(|g| g.seen()) { l.push(json!(["v", p.ip().to_string(), p.port()])); } l
    }
    fn about(&self, net: u32) -> Value { let r: Map<String, Value> = self.links.iter().filter(|l| l.net == net && l.straight()).map(|l| (l.id.clone(), json!(l.best().unwrap().rtt.round() as i64))).collect(); json!({ "v": 1, "id": self.id, "n": self.opt.nick, "ip": text(self.ip), "c": self.spots(), "ver": VERSION, "g": if self.opt.presence { self.game.as_str() } else { "" }, "r": r, "rl": self.opt.relay }) }
    fn send_hello(&mut self, i: usize, o: &mut Out) {
        let mut j = self.about(self.nets[i].no); let me = b64encode(&self.me.public); let n = &mut self.nets[i]; j.put("s", me); j.put("e", b64encode(&n.once.public)); if std::mem::take(&mut n.ask) { j.put("q", 1); } n.last_hello = now(); let note = n.signal.note(j.to_string().as_bytes());
        for m in self.servers.iter().filter(|m| m.connected()) { let (m, t, note) = (m.clone(), n.topic.clone(), note.clone()); o.job(move || go(move || m.publish(&t, &note))); }
    }
    /// says goodbye. wait: the caller sends the notes, and waits for that
    fn bye(&mut self, no: u32, o: &mut Out, wait: bool) -> Vec<(Arc<Meeting>, String, Vec<u8>)> {
        let me = b64encode(&self.me.public); let j = { let id = self.id.clone(); let n = self.net(no); json!({ "v": 1, "id": id, "e": b64encode(&n.once.public), "s": me, "bye": 1 }) }; for i in 0..self.links.len() { if self.links[i].net == no && self.links[i].best != 0 { self.write(i, &json!({ "k": "bye" }), o); } }
        let n = self.nets.iter().find(|n| n.no == no).unwrap(); let note = n.signal.note(j.to_string().as_bytes()); let l: Vec<_> = self.servers.iter().filter(|m| m.connected()).map(|m| (m.clone(), n.topic.clone(), note.clone())).collect(); if wait { return l; } for (m, t, note) in l { o.job(move || go(move || m.publish(&t, &note))); } vec![]
    }
    fn heard(&mut self, topic: &str, d: &[u8], o: &mut Out) {
        let Some(ni) = self.nets.iter().position(|n| n.topic == topic) else { return }; let Some(j) = self.nets[ni].signal.read(d).and_then(|p| serde_json::from_slice::<Value>(&p).ok()) else { return }; let id = j.s("id").to_string(); if id.is_empty() || id == self.id || j.i("v") != 1 { return; }
        let (Some(st), Some(once)) = (b64bytes(j.s("s")), b64bytes(j.s("e"))) else { return }; if st.len() != 64 || once.len() != 64 || seal::id_of(&st) != id { return; } let no = self.nets[ni].no; let (t, bye) = (now(), j.b("bye"));
        let li = match self.find(no, &id) { Some(i) => i, None => { if self.links.iter().filter(|l| l.net == no).count() > 200 { return; } self.links.push(Link::new(no, &id)); self.links.len() - 1 } };
        if self.links[li].once != once {
            if bye { return; } let n = &mut self.nets[ni]; let Ok(s) = Session::new(&n.secret, &self.id, &id, &self.me, &n.once, &st, &once) else { return }; if !j.b("q") { n.ask = false; } n.next_hello = n.next_hello.min(t + 100 + (rnd() % 300) as i64); // they may not know us yet
            let l = &mut self.links[li]; if let Some(x) = &l.s { self.by.remove(&x.rx_index); } self.by.insert(s.rx_index, li); l.once = once; l.ways.clear(); l.best = 0; l.reach.clear(); l.s = Some(s);
        } else if bye { let l = &mut self.links[li]; l.best = 0; l.ways.clear(); l.spots.clear(); l.last_rx = NEVER; return; }
        self.links[li].last_note = t; self.learn(li, &j, o); let n = &mut self.nets[ni]; if j.b("q") && t - n.last_hello > 1500 { n.next_hello = n.next_hello.min(t + 100 + (rnd() % 400) as i64); }
    }
    /// what a member says about themselves (in a note, or over an open path)
    fn learn(&mut self, li: usize, j: &Value, o: &mut Out) {
        let l = &mut self.links[li]; l.nick = cut(j.s("n"), 32); l.ver = cut(j.s("ver"), 16); l.game = cut(j.s("g"), 80); if let Some(ip) = ip4(j.s("ip")).filter(|i| i >> 16 == HOME) { l.ip = ip; } l.reach = if !j.has("rl") || j.b("rl") { j.at("r").as_object().map_or(HashMap::new(), |m| m.iter().map(|(k, v)| (k.clone(), number(v).unwrap_or(0.0) as i64)).collect()) } else { HashMap::new() };
        let spots: Vec<Spot> = j.a("c").iter().take(8).filter_map(|c| { let ip: IpAddr = c.s("1").parse().ok()?; let p = c.i("2"); if ip.is_loopback() || !(1..65536).contains(&p) { return None; } Some(Spot { kind: *c.s("0").as_bytes().first()?, at: (ip, p as u16).into() }) }).collect(); if spots != l.spots { l.spots = spots; l.burst = now() + 12_000; }
        if l.ip == self.ip && self.id > l.id { // two members with the same address: the one with the higher id moves
            let used: HashSet<u32> = self.links.iter().map(|l| l.ip).chain([self.ip]).collect(); if let Some(ip) = (1..200).map(|i| address(&self.id, i)).find(|a| !used.contains(a)) { self.ip = ip; } let ip = self.ip; o.job(move || { friends::save_ip(ip); log("LAN: address changed (another member has the old one)"); go(numbered); }); self.hello(100, o);
        } self.t_route = 0; o.news = true;
    }

    // ---------- the clockwork ----------
    fn step(&mut self, o: &mut Out) -> u64 {
        let t = now(); if t >= self.t_stun { let i = self.turn; self.turn += 1; self.t_stun = t + if i % 12 < 4 { 1200 } else { 18_000 }; for g in [0, 2] { if let Some(g) = self.gates[g].clone() { o.job(move || g.ask_where(STUN[i % 3])); } } } // keeps the router's door open, and notices a new address
        let met = self.servers.iter().any(|s| s.connected()); for i in 0..self.nets.len() { let n = &mut self.nets[i]; if t < n.next_hello || !met { continue; } if t - n.last_hello < 900 { n.next_hello = n.last_hello + 900; continue; } let no = n.no; let some = self.links.iter().any(|l| l.net == no && l.online); self.nets[i].next_hello = t + if some { 180_000 } else { 45_000 }; self.send_hello(i, o); }
        let mut busy = false; for l in 0..self.links.len() { self.care(l, t, o); let l = &self.links[l]; busy |= l.online || t < l.burst || !l.out.is_empty(); }
        if t >= self.t_route { self.t_route = t + 1000; let mut l: Vec<(f64, usize)> = self.links.iter().enumerate().filter(|(_, l)| l.online && l.ip != 0).map(|(i, l)| (l.best().map_or(1e9, |w| w.score()), i)).collect(); l.sort_by(|a, b| a.0.total_cmp(&b.0)); self.route.clear(); for (_, i) in l { let x = &self.links[i]; if !self.route.iter().any(|r| r.0 == x.ip || self.links[r.1].id == x.id) { self.route.push((x.ip, i)); } } }
        if busy { 200 } else { self.nets.iter().map(|n| n.next_hello).chain([self.t_gates, self.t_stun]).min().map_or(1000, |n| (n - t).clamp(200, 1000) as u64) }
    }
    fn care(&mut self, li: usize, t: i64, o: &mut Out) {
        if self.links[li].s.is_none() { return; } let spots = self.links[li].spots.clone(); let mine = self.gates[0].as_ref().and_then(|g| g.seen()); let (net, id) = (self.links[li].net, self.links[li].id.clone());
        for c in &spots { for gi in 0..3 { let Some(g) = &self.gates[gi] else { continue }; let home = c.kind == b'l' || c.kind == b'6'; if c.at.is_ipv6() != (gi == 1) || gi == 2 && home { continue; } if c.kind == b'l' && !same_home(c.at.ip(), &g.local) && mine.map_or(false, |m| !spots.iter().any(|x| x.kind == b'd' && x.at.ip() == IpAddr::V4(*m.ip()))) { continue; } self.way(li, gi, c.at, ""); } } // every port of ours × every address of theirs, but no home address of another home
        if !self.links[li].ways.iter().any(|w| w.relay.is_empty() && w.alive(t)) { let l: Vec<String> = self.links.iter().filter(|r| r.net == net && r.id != id && r.straight() && r.reach.contains_key(&id) && !self.opt.blocked.contains(&r.id)).map(|r| r.id.clone()).collect(); for r in l { self.way(li, NONE, SocketAddr::from(([0; 4], 0)), &r); } } // nobody gets through directly: a member who reaches both sides passes it on
        let best = self.links[li].best; let burst = t < self.links[li].burst; let mut i = 0;
        while i < self.links[li].ways.len() {
            let w = &self.links[li].ways[i]; let alive = w.alive(t); if !w.relay.is_empty() && !alive && !self.find(net, &w.relay).map_or(false, |r| self.links[r].straight()) || w.relay.is_empty() && t - w.last_rx > 60_000 && !spots.iter().any(|s| s.at == w.at) { self.links[li].ways.remove(i); continue; }
            if t >= w.next_ping { let next = if w.id == best { if self.fast { 1000 } else if t - w.last_rx > 3000 { 700 } else { 2000 } } else if alive { 5000 } else if burst { 400 } else if best == 0 { 5000 } else { 30_000 }; let w = &mut self.links[li].ways[i]; w.next_ping = t + next; let s = w.sent(); self.send(li, i, PING, &[&s.to_le_bytes()], o); let w = &mut self.links[li].ways[i]; if t >= w.next_loss { w.next_loss = t + 2000; let lost = if alive { w.loss() } else { 0 }; w.lossy = lost >= if w.lossy { 2 } else { 5 }; } } i += 1;
        }
        // the best path: lowest ping, and it only changes when another one is clearly better
        let l = &mut self.links[li]; let mut pick: Option<usize> = None; for (i, w) in l.ways.iter().enumerate() { if w.alive(t) && pick.map_or(true, |p| w.score() < l.ways[p].score()) { pick = Some(i); } }
        if let Some(b) = l.best_at() { match pick { Some(p) => if l.ways[b].alive(t) && l.ways[p].score() > l.ways[b].score() * 0.85 - 3.0 { pick = Some(b); }, None => if t - l.ways[b].last_rx < 25_000 { pick = Some(b); } } } // it may only be stuck for a moment
        let id = pick.map_or(0, |p| l.ways[p].id); if id != l.best { l.best = id; l.next_info = 0; self.t_route = 0; if let Some(p) = pick { let w = &l.ways[p]; let m = format!("LAN: {} connected ({}, {:.0} ms)", l.nick, w.kind, w.rtt); o.job(move || log(m)); } }
        let on = id != 0 || t - l.last_rx < 9000; if on != l.online { l.online = on; l.since = t; self.t_route = 0; o.news = true; if !on { l.burst = t + 12_000; let n = self.net(net); n.ask = true; n.next_hello = n.next_hello.min(t + 1000); } }
        let l = &mut self.links[li]; if l.best != 0 && t >= l.next_info { l.next_info = t + 15_000; let mut j = self.about(net); j.put("k", "i"); self.write(li, &j, o); }
        let l = &mut self.links[li]; let rtt = l.best().map_or(300.0, |w| w.rtt); let mut due = vec![]; l.out.retain_mut(|m| { if t < m.next { return true; } m.tries += 1; if m.tries > 14 { return false; } m.next = t + ((rtt * 2.5) as i64).max(400) + m.tries as i64 * 60; due.push(m.id); true }); for id in due { self.post(li, id, o); }
    }
    fn way(&mut self, li: usize, gate: usize, at: SocketAddr, relay: &str) -> usize {
        let l = &mut self.links[li]; if let Some(i) = l.ways.iter().position(|w| if relay.is_empty() { w.gate == gate && w.at == at && w.relay.is_empty() } else { w.relay == relay }) { return i; }
        let kind = if !relay.is_empty() { "relay" } else if gate == 2 || l.spots.iter().any(|s| s.kind == b'v' && s.at.ip() == at.ip()) { "vpn" } else if private(at.ip()) { "lan" } else { "direct" };
        l.ways.push(Way { id: count(), gate, at, relay: relay.into(), kind, rtt: -1.0, jitter: 0.0, last_rx: NEVER, next_ping: 0, seq: 0, seqs: [0; 32], sent: [0.0; 32], ok: 0, lossy: false, next_loss: 0 }); l.ways.len() - 1
    }

    // ---------- packets ----------
    fn send(&mut self, li: usize, wi: usize, kind: u8, body: &[&[u8]], o: &mut Out) {
        let l = &mut self.links[li]; let Some(s) = &mut l.s else { return }; let p = s.seal(kind, body, ROOM); let w = &l.ways[wi]; if w.relay.is_empty() { if let Some(g) = self.gates.get(w.gate).and_then(|g| g.clone()) { let twice = w.lossy && kind == DATA && p.len() < 740; o.send.push((g, w.at, p, twice)); } return; }
        let (net, id, relay) = (l.net, id8(&l.id), w.relay.clone()); let Some(ri) = self.find(net, &relay) else { return }; let Some(b) = self.links[ri].best_at() else { return }; if self.links[ri].ways[b].relay.is_empty() { self.send(ri, b, PASS_ON, &[&id, &p[ROOM..]], o); }
    }
    fn packet(&mut self, gate: usize, from: SocketAddr, via: Option<usize>, b: &mut [u8], o: &mut Out) {
        if b.len() < OVER + 1 { return; } let Some(&li) = self.by.get(&u32::from_le_bytes([b[0], b[1], b[2], b[3]])) else { return }; let Some(d) = self.links[li].s.as_mut().and_then(|s| s.open(b)) else { return }; if d.is_empty() { return; }
        let relay = via.map_or(String::new(), |v| self.links[v].id.clone()); let wi = self.way(li, gate, from, &relay); let t = now(); let l = &mut self.links[li]; l.last_rx = t; l.ways[wi].last_rx = t; let n = d.len(); let kind = d[0]; let d = &mut d[1..];
        match kind {
            DATA => { l.rx += n as u64; let ip = l.ip; if self.opt.blocked.contains(&self.links[li].id) || !self.welcome(ip, d) { return; } if let Some(c) = &self.tun { c.write(d); } }
            PING if n >= 5 => { let w = &mut l.ways[wi]; if !w.alive(t) && w.next_ping > t + 500 { w.next_ping = 0; } self.send(li, wi, PONG, &[&d[..4]], o); }
            PONG if n >= 5 => { let w = &mut l.ways[wi]; let new = w.rtt < 0.0; w.got(u32::from_le_bytes([d[0], d[1], d[2], d[3]])); if new && l.best == 0 { l.best = l.ways[wi].id; } }
            NOTE => { let d = d.to_vec(); self.part(li, &d, o); }
            ACK if n >= 6 => { let id = u32::from_le_bytes([d[0], d[1], d[2], d[3]]); if let Some(i) = l.out.iter().position(|m| m.id == id) { if let Some(k) = l.out[i].ok.get_mut(d[4] as usize) { *k = true; } if l.out[i].ok.iter().all(|x| *x) { l.out.remove(i); } } }
            PASS_ON if n > 10 && via.is_none() && self.opt.relay => { let (net, id) = (l.net, l.id.clone()); if self.opt.blocked.contains(&id) { return; } let to = super::tls::hex(&d[..8]); if let Some(ti) = self.find(net, &to) { if let Some(b) = self.links[ti].best_at() { if self.links[ti].ways[b].relay.is_empty() { self.send(ti, b, PASSED, &[&id8(&id), &d[8..]], o); } } } }
            PASSED if n > 10 && via.is_none() => { let net = l.net; let from = super::tls::hex(&d[..8]); if let Some(s) = self.find(net, &from) { if s != li { self.packet(NONE, SocketAddr::from(([0; 4], 0)), Some(li), &mut d[8..], o); } } }
            _ => {}
        }
    }

    // ---------- messages between members (each part is confirmed, or sent again) ----------
    fn write(&mut self, li: usize, j: &Value, o: &mut Out) {
        let t = j.to_string().into_bytes(); let n = t.len().div_ceil(1000).max(1); if n > 60 { return; } let id = u32::from_le_bytes(random::<4>()); let parts: Vec<Vec<u8>> = t.chunks(1000).enumerate().map(|(i, c)| { let mut p = id.to_le_bytes().to_vec(); p.push(i as u8); p.push(n as u8); p.extend_from_slice(c); p }).collect();
        let l = &mut self.links[li]; let rtt = l.best().map_or(300.0, |w| w.rtt); l.out.push(Letter { id, ok: vec![false; parts.len()], parts, tries: 0, next: now() + ((rtt * 2.5) as i64).max(400) }); self.post(li, id, o);
    }
    fn post(&mut self, li: usize, id: u32, o: &mut Out) { let l = &self.links[li]; let Some(w) = l.best_at() else { return }; let Some(m) = l.out.iter().find(|m| m.id == id) else { return }; let left: Vec<Vec<u8>> = m.parts.iter().zip(&m.ok).filter(|x| !x.1).map(|x| x.0.clone()).collect(); for p in left { self.send(li, w, NOTE, &[&p], o); } }
    fn part(&mut self, li: usize, d: &[u8], o: &mut Out) {
        if d.len() < 6 { return; } let id = u32::from_le_bytes([d[0], d[1], d[2], d[3]]); let (i, n) = (d[4] as usize, d[5] as usize); if n == 0 || i >= n || n > 60 { return; } if let Some(w) = self.links[li].best_at() { self.send(li, w, ACK, &[&d[..5]], o); }
        let l = &mut self.links[li]; if l.done.contains(&id) { return; } if !l.parts.contains_key(&id) && l.parts.len() > 20 { l.parts.clear(); } let p = l.parts.entry(id).or_insert_with(|| vec![None; n]); if p.len() != n { return; } p[i] = Some(d[6..].to_vec()); if p.iter().any(|x| x.is_none()) { return; }
        let all: Vec<u8> = l.parts.remove(&id).unwrap().into_iter().flatten().flatten().collect(); l.done.push_back(id); while l.done.len() > 100 { l.done.pop_front(); } let Ok(j) = serde_json::from_slice::<Value>(&all) else { return };
        match j.s("k") { "i" => self.learn(li, &j, o), "bye" => { l.best = 0; l.ways.clear(); l.spots.clear(); l.last_rx = NEVER; } _ => if !self.opt.blocked.contains(&l.id) { let p = self.peer(li); o.msgs.push((p, j)); } }
    }
    fn peer(&self, li: usize) -> Peer { let l = &self.links[li]; Peer { net: self.nets.iter().find(|n| n.no == l.net).map_or(String::new(), |n| n.key.clone()), id: l.id.clone(), nick: l.nick.clone(), ip: l.ip, online: l.online } }
}
/// (a meeting server's thread) somebody left a note in a room
pub fn note(topic: &str, d: &[u8]) { on(|e, o| e.heard(topic, d, o)); kick(); }
/// to everybody in a network, or to one member → how many it went to
pub fn tell(net: &str, to: &str, j: &Value) -> usize { on(|e, o| { let Some(no) = e.nets.iter().find(|n| n.key == net).map(|n| n.no) else { return 0 }; let l: Vec<usize> = e.links.iter().enumerate().filter(|(_, l)| l.net == no && l.online && (to.is_empty() || l.id == to) && !e.opt.blocked.contains(&l.id)).map(|x| x.0).collect(); for i in &l { e.write(*i, j, o); } l.len() }).unwrap_or(0) }
pub fn peer(net: &str, id: &str) -> Option<Peer> { look(|e| { let no = e.nets.iter().find(|n| n.key == net)?.no; e.find(no, id).map(|i| e.peer(i)) }).flatten() }
pub fn me() -> Option<(String, u32)> { look(|e| (e.opt.nick.clone(), e.ip)) }
pub fn view() -> View {
    look(|e| { let t = now(); let g = &e.gates[0]; let mut v = View { on: true, ip: text(e.ip), card: e.tun.is_some(), error: e.error.clone(), nat: g.as_ref().map_or("off", |g| g.nat()), vpn: e.gates[2].as_ref().map_or(false, |g| g.seen().is_some()), meeting: e.servers.iter().filter(|s| s.connected()).count(), nets: vec![] };
        for n in &e.nets { let mut l: Vec<Member> = e.links.iter().filter(|l| l.net == n.no && !l.nick.is_empty() && (l.online || t - l.last_rx.max(l.last_note) < 3_600_000)).map(|l| { let w = l.best(); Member { id: l.id.clone(), nick: l.nick.clone(), ip: text(l.ip), online: l.online, ping: w.filter(|w| w.rtt >= 0.0).map_or(-1, |w| (w.rtt.round() as i64).max(1)), jitter: w.map_or(0, |w| w.jitter.round() as i64), loss: w.map_or(0, |w| w.loss()), twice: w.map_or(false, |w| w.lossy), path: w.map_or("", |w| w.kind), via: w.filter(|w| !w.relay.is_empty()).and_then(|w| e.find(n.no, &w.relay)).map_or(String::new(), |r| e.links[r].nick.clone()), rx: l.rx, tx: l.tx, game: l.game.clone(), blocked: e.opt.blocked.contains(&l.id), seconds: if l.online { (t - l.since) / 1000 } else { 0 }, trying: !l.online && t - l.last_note < 60_000 && !l.spots.is_empty() } }).collect(); l.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.nick.to_lowercase().cmp(&b.nick.to_lowercase()))); v.nets.push((n.key.clone(), l)); } v }).unwrap_or_default()
}
/// for tests: the meeting servers and how they are reached
pub fn report() -> String { look(|e| format!("{:?} nat {:?} six {} vpn {:?} port {}", e.servers.iter().map(|s| (s.host.clone(), s.connected(), s.said())).collect::<Vec<_>>(), e.gates[0].as_ref().map(|g| g.nat()), e.gates[1].is_some(), e.gates[2].as_ref().map(|g| g.nat()), e.port)).unwrap_or("off".into()) }

fn tick() -> u64 { if on(|e, _| { let t = now(); let due = t >= e.t_gates; if due { e.t_gates = t + 5000; } due }) == Some(true) { gates(); } on(|e, o| e.step(o)).unwrap_or(1000) }

// ---------- ports to the internet ----------
fn close_gate(i: usize) { let g = on(|e, _| { for l in &mut e.links { if l.best().map_or(false, |w| w.gate == i) { l.best = 0; } l.ways.retain(|w| w.gate != i); } e.gates[i].take() }).flatten(); if let Some(g) = g { g.close(); } }
fn gates() {
    let Some((path, port)) = look(|e| (e.opt.path.clone(), e.port)) else { return }; let i = links::main_index(); let l = if path == "vpn" { None } else { links::all().into_iter().find(|l| l.index == i) };
    let six = l.as_ref().and_then(|l| links::cards().into_iter().find(|c| c.id == l.id)).and_then(|c| c.ips.into_iter().find(|a| a.parse::<Ipv6Addr>().map_or(false, |a| a.segments()[0] & 0xE000 == 0x2000))); let socks = if path == "direct" { 0 } else { vpn_socks() }; let mut changed = false;
    let want = [l.as_ref().map(|l| (format!("4|{i}|{}", l.ip), l.ip.clone())), six.map(|a| (format!("6|{i}|{a}"), a)), (socks > 0).then(|| (format!("v|{socks}"), "127.0.0.1".to_string()))];
    for (n, w) in want.into_iter().enumerate() {
        let have = look(|e| e.gates[n].as_ref().map(|g| (g.key.clone(), g.dead()))).flatten(); if have.as_ref().map(|h| h.0.as_str()) == w.as_ref().map(|w| w.0.as_str()) && have.as_ref().map_or(true, |h| !h.1) { continue; } if have.is_some() { close_gate(n); changed |= w.is_none(); }
        let Some((key, local)) = w else { continue }; let g = if n == 2 { Gate::vpn(key, socks as u16) } else { Gate::straight(n, key, local, i, port) }; if let Ok(g) = g { let g = Arc::new(g); let k = g.clone(); if on(move |e, _| e.gates[n] = Some(k)).is_none() { return; } go(move || g.read()); changed = true; }
    }
    if changed { on(|e, o| { if let Some(g) = e.gates[0].clone() { if e.port == 0 { e.port = g.port; } if e.opt.upnp { let p = g.port; o.job(move || go(move || if lan::upnp(p, true, "UDP").is_ok() { on(|e, o| { e.upnp = p; g.st.lock().unwrap().router = p; e.hello(200, o); }); kick(); })); } } e.t_stun = 0; e.hello(500, o); o.news = true; }); }
}
#[derive(Default)] struct Seen { /** the address the internet sees */ seen: Option<SocketAddrV4>, router: u16, asked: Vec<([u8; 12], &'static str)>, ports: HashMap<&'static str, u16> }
/// One UDP port to the outside: straight through the network card (4 or 6), or through the VPN server.
struct Gate { n: usize, key: String, local: String, port: u16, s: UdpSocket, relay: Option<SocketAddr>, control: Option<TcpStream>, over: AtomicBool, st: Mutex<Seen> }
impl Gate {
    fn tune(s: &UdpSocket) { let h = SOCKET(s.as_raw_socket() as usize); unsafe { for o in [SO_RCVBUF, SO_SNDBUF] { setsockopt(h, SOL_SOCKET, o, Some(&(1i32 << 20).to_ne_bytes())); } let (off, mut n) = (0u32, 0u32); WSAIoctl(h, 0x9800_000C, Some(&off as *const _ as *const _), 4, None, 0, &mut n, None, None); } let _ = s.set_read_timeout(Some(Duration::from_secs(20))); } // an "unreachable" answer must not close the port
    /// this network card, whatever the routing table says: V2Link's own VPN must not carry it a second time
    fn straight(n: usize, key: String, local: String, card: u32, port: u16) -> std::io::Result<Gate> { let any = if n == 1 { IpAddr::V6(Ipv6Addr::UNSPECIFIED) } else { IpAddr::V4(Ipv4Addr::UNSPECIFIED) }; let s = UdpSocket::bind((any, port)).or_else(|_| UdpSocket::bind((any, 0)))?; links::pin(&s, card); Gate::tune(&s); let port = s.local_addr()?.port(); Ok(Gate { n, key, local, port, s, relay: None, control: None, over: AtomicBool::new(false), st: Mutex::default() }) }
    fn vpn(key: String, port: u16) -> std::io::Result<Gate> {
        let bad = || std::io::Error::other("refused"); let mut c = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(3))?; c.set_read_timeout(Some(Duration::from_secs(5)))?; let mut b = [0u8; 10]; c.write_all(&[5, 1, 0])?; c.read_exact(&mut b[..2])?; if b[1] != 0 { return Err(bad()); } c.write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0])?; c.read_exact(&mut b)?; if b[1] != 0 { return Err(bad()); }
        let s = UdpSocket::bind(("127.0.0.1", 0))?; Gate::tune(&s); c.set_nonblocking(true)?; let port = s.local_addr()?.port(); Ok(Gate { n: 2, key, local: "127.0.0.1".into(), port, s, relay: Some(SocketAddr::from(([127, 0, 0, 1], u16::from_be_bytes([b[8], b[9]])))), control: Some(c), over: AtomicBool::new(false), st: Mutex::default() })
    }
    /// the engine closed it: the VPN was turned off
    fn dead(&self) -> bool { self.over.load(Relaxed) || self.control.as_ref().map_or(false, |c| !matches!(c.peek(&mut [0u8; 1]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)) }
    fn seen(&self) -> Option<SocketAddrV4> { self.st.lock().unwrap().seen }
    /// open: the router keeps one door for everybody · strict: a new one for each address (hard to reach directly)
    fn nat(&self) -> &'static str { let s = self.st.lock().unwrap(); match s.seen { None => "unknown", Some(p) if p.ip().to_string() == self.local => "public", _ => if s.ports.values().collect::<HashSet<_>>().len() > 1 { "strict" } else { "open" } } }
    fn close(&self) { if self.over.swap(true, Relaxed) { return; } let to = SocketAddr::new(if self.n == 1 { Ipv6Addr::LOCALHOST.into() } else { Ipv4Addr::LOCALHOST.into() }, self.port); if let Ok(s) = UdpSocket::bind((to.ip(), 0)) { let _ = s.send_to(&[0], to); } } // wakes the reader up
    /// b starts with ROOM free bytes
    fn send(&self, to: SocketAddr, b: &[u8]) {
        if self.over.load(Relaxed) { return; } let _ = match (self.relay, to) { (None, _) => self.s.send_to(&b[ROOM..], to), (Some(r), SocketAddr::V4(a)) => { let mut p = b.to_vec(); p[..4].copy_from_slice(&[0, 0, 0, 1]); p[4..8].copy_from_slice(&a.ip().octets()); p[8..10].copy_from_slice(&a.port().to_be_bytes()); self.s.send_to(&p, r) } _ => return };
    }
    fn read(&self) {
        unsafe { use windows::Win32::System::Threading::*; let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL); } let mut b = [0u8; 4096];
        while !self.over.load(Relaxed) {
            let (mut n, mut from) = match self.s.recv_from(&mut b) { Ok(x) => x, Err(e) => { if e.kind() != std::io::ErrorKind::TimedOut && e.kind() != std::io::ErrorKind::WouldBlock { nap(5); } continue } }; let mut at = 0;
            if self.n == 2 { if n < 10 || b[2] != 0 { continue; } if b[3] == 1 { from = SocketAddr::from(([b[4], b[5], b[6], b[7]], u16::from_be_bytes([b[8], b[9]]))); at = 10; } else if b[3] == 4 && n > 22 { let a: [u8; 16] = b[4..20].try_into().unwrap(); let a = Ipv6Addr::from(a); from = SocketAddr::new(a.to_ipv4_mapped().map_or(a.into(), |v| v.into()), u16::from_be_bytes([b[20], b[21]])); at = 22; } else { continue; } n -= at; }
            let d = &mut b[at..at + n]; if n >= 20 && d[4..8] == [0x21, 0x12, 0xA4, 0x42] { let who = { let mut s = self.st.lock().unwrap(); s.asked.iter().position(|a| a.0 == d[8..20]).map(|i| s.asked.remove(i).1) }; if let Some(w) = who { self.found(d, w); continue; } }
            on(|e, o| if e.gates[self.n].as_ref().map_or(false, |g| std::ptr::eq(&**g, self)) { e.packet(self.n, from, None, d, o); });
        }
    }
    /// asks a public server which address and port the internet sees for this port
    fn ask_where(self: Arc<Self>, server: &'static str) {
        static NAMES: Mutex<Vec<(&str, SocketAddr)>> = Mutex::new(vec![]); let known = NAMES.lock().unwrap().iter().find(|n| n.0 == server).map(|n| n.1);
        let ask = move |g: Arc<Gate>, a: SocketAddr| { let id = random::<12>(); let mut b = vec![0u8; ROOM]; b.extend([0, 1, 0, 0, 0x21, 0x12, 0xA4, 0x42]); b.extend(id); { let mut s = g.st.lock().unwrap(); if s.asked.len() > 30 { s.asked.clear(); } s.asked.push((id, server)); } g.send(a, &b); };
        match known { Some(a) => ask(self, a), None => go(move || if let Some(a) = server.to_socket_addrs().ok().and_then(|mut l| l.find(|a| a.is_ipv4())) { NAMES.lock().unwrap().push((server, a)); ask(self, a); }) }
    }
    fn found(&self, d: &[u8], who: &'static str) {
        let mut i = 20; while i + 4 <= d.len() { let (kind, len) = (u16::from_be_bytes([d[i], d[i + 1]]), u16::from_be_bytes([d[i + 2], d[i + 3]]) as usize); if (kind == 0x20 || kind == 1) && len >= 8 && i + 12 <= d.len() && d[i + 5] == 1 {
            let mut p = u16::from_be_bytes([d[i + 6], d[i + 7]]); let mut a = be(d, i + 8); if kind == 0x20 { p ^= 0x2112; a ^= 0x2112_A442; } let new = SocketAddrV4::new(a.into(), p); let changed = { let mut s = self.st.lock().unwrap(); s.ports.insert(who, p); let strict = s.ports.values().collect::<HashSet<_>>().len() > 1; let c = s.seen.map_or(true, |o| o.ip() != new.ip() || o.port() != p && !strict); if c { s.seen = Some(new); } c }; if changed { on(|e, o| { e.hello(300, o); o.news = true; }); kick(); } return; } i += 4 + len + (4 - len % 4) % 4; }
    }
}

// A path that loses packets (common through VPN servers): game packets are small, so a second copy follows a moment later. The receiver throws
// away whichever comes second. 15 % loss becomes about 2 %.
static AGAIN: (Mutex<(VecDeque<(Instant, Arc<Gate>, SocketAddr, Vec<u8>)>, bool)>, Condvar) = (Mutex::new((VecDeque::new(), false)), Condvar::new());
fn again(g: Arc<Gate>, to: SocketAddr, b: Vec<u8>) {
    let mut q = AGAIN.0.lock().unwrap(); if q.0.len() > 400 { return; } q.0.push_back((Instant::now() + Duration::from_millis(18), g, to, b)); AGAIN.1.notify_one(); if q.1 { return; } q.1 = true;
    go(|| { loop { let mut q = AGAIN.0.lock().unwrap(); if q.0.is_empty() { q = AGAIN.1.wait_timeout(q, Duration::from_secs(10)).unwrap().0; if q.0.is_empty() { q.1 = false; return; } } let (at, g, to, b) = q.0.pop_front().unwrap(); drop(q); let left = at.saturating_duration_since(Instant::now()); if !left.is_zero() { std::thread::sleep(left); } g.send(to, &b); } });
}
