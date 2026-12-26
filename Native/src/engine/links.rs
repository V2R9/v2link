//! The internet connections of this PC (home cable, Wi-Fi, a phone on USB…): which there are, how good each one is right now, and which
//! one Windows uses first. Every measurement is pinned to its network card, so it is right even while V2Link's own card takes everything.
use super::nettools::{dial_card, knock, ping, Echo};
use super::sys::{self, from_wide, go, is_admin, log, nap, write_atomic, HKLM};
use super::tls::Tls;
use super::{dns, road, timer, wifi};
use crate::logic::common::now;
use crate::logic::json::*;
use crate::logic::parser::Res;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;
use std::os::windows::io::AsRawSocket;
use windows::core::PWSTR;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::*;
use windows::Win32::Networking::WinSock::*;

#[derive(Clone, Default, Debug)]
pub struct Card { pub id: String, pub index: u32, pub name: String, pub desc: String, pub up: bool, pub gateway: bool, pub virt: bool, pub kind: u32, pub ips: Vec<String>, pub gateways: Vec<String>, pub dns: Vec<String>, pub mac: String, pub mtu: u32, pub speed: u64, pub metric: u32, pub luid: u64 }
fn pw(p: PWSTR) -> String { if p.is_null() { String::new() } else { unsafe { from_wide(p.as_wide()) } } }
fn addr(s: &SOCKET_ADDRESS) -> String { unsafe { if s.lpSockaddr.is_null() { return String::new(); } match (*s.lpSockaddr).sa_family { AF_INET => { let a = &*(s.lpSockaddr as *const SOCKADDR_IN); std::net::Ipv4Addr::from(u32::from_be(a.sin_addr.S_un.S_addr)).to_string() } AF_INET6 => { let a = &*(s.lpSockaddr as *const SOCKADDR_IN6); std::net::Ipv6Addr::from(a.sin6_addr.u.Byte).to_string() } _ => String::new() } } }
/// asked straight from Windows: a few milliseconds (.NET's own way took two hundred)
pub fn cards() -> Vec<Card> {
    let mut l = vec![]; let mut n = 32_768u32; let mut b: Vec<u64>;
    unsafe {
        loop { b = vec![0u64; n as usize / 8 + 1]; let r = GetAdaptersAddresses(AF_UNSPEC.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST, None, Some(b.as_mut_ptr() as *mut _), &mut n); if r == 111 { continue; } if r != 0 { return l; } break; }
        let mut p = b.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !p.is_null() {
            let a = &*p; let mut c = Card { id: a.AdapterName.to_string().unwrap_or_default(), index: a.Anonymous1.Anonymous.IfIndex, name: pw(a.FriendlyName), desc: pw(a.Description), up: a.OperStatus == IfOperStatusUp, kind: a.IfType, mtu: a.Mtu, speed: a.TransmitLinkSpeed, metric: a.Ipv4Metric, luid: a.Luid.Value, ..Default::default() };
            c.virt = c.kind == 24 || c.kind == 131; c.mac = a.PhysicalAddress[..a.PhysicalAddressLength as usize].iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(":"); if c.speed == u64::MAX { c.speed = 0; }
            let mut u = a.FirstUnicastAddress; while !u.is_null() { c.ips.push(addr(&(*u).Address)); u = (*u).Next; } let mut g = a.FirstGatewayAddress; while !g.is_null() { let x = addr(&(*g).Address); if x.contains('.') && x != "0.0.0.0" { c.gateway = true; } c.gateways.push(x); g = (*g).Next; } let mut d = a.FirstDnsServerAddress; while !d.is_null() { c.dns.push(addr(&(*d).Address)); d = (*d).Next; } l.push(c); p = a.Next;
        }
    }
    l
}
/// this socket only uses that card
pub fn pin(s: &impl AsRawSocket, index: u32) { if index != 0 { unsafe { let v = index.to_be_bytes(); let _ = setsockopt(SOCKET(s.as_raw_socket() as usize), IPPROTO_IP.0, IP_UNICAST_IF, Some(&v)); let _ = setsockopt(SOCKET(s.as_raw_socket() as usize), IPPROTO_IPV6.0, IPV6_UNICAST_IF, Some(&index.to_ne_bytes())); } } }

// ---------- the ones with a way to the internet ----------
#[derive(Clone, Default, Debug)] pub struct Link { pub id: String, pub name: String, /** cable, wifi, phone, hotspot, bluetooth, mobile */ pub kind: &'static str, pub desc: String, pub ip: String, pub gateway: String, pub ssid: String, pub index: u32, pub mtu: u32, /** -1: no Wi-Fi */ pub signal: i32, pub channel: u32, pub rate: u64, pub metric: u32 }
const NOT_REAL: [&str; 19] = ["v2link", "wintun", "wireguard", "tap-", "tailscale", "zerotier", "openvpn", "radmin", "hamachi", "hyper-v", "vmware", "virtualbox", "vethernet", "npcap", "fortinet", "cisco anyconnect", "loopback", "nordlynx", "protonvpn"];
static LIST: Mutex<(i64, Vec<Link>)> = Mutex::new((0, vec![])); static MAIN: Mutex<String> = Mutex::new(String::new());
/// kept for a second and a half: several parts ask at the same time
pub fn all() -> Vec<Link> { let mut g = LIST.lock().unwrap(); if now() - g.0 > 1500 { g.1 = read(); g.0 = now(); } g.1.clone() }
fn read() -> Vec<Link> {
    let mut l: Vec<Link> = cards().into_iter().filter(|c| c.up && c.gateway && !c.virt).filter_map(|c| {
        let (n, d) = (c.name.to_lowercase(), c.desc.to_lowercase()); if NOT_REAL.iter().any(|x| n.contains(x) || d.contains(x)) { return None; } let ip = c.ips.iter().find(|x| x.contains('.') && !x.starts_with("169.254."))?.clone(); let gateway = c.gateways.iter().find(|x| x.contains('.') && *x != "0.0.0.0")?.clone();
        let hot = gateway == "172.20.10.1" || gateway == "192.168.43.1" || gateway == "192.168.49.1" || gateway == "192.168.137.1"; let kind = if d.contains("remote ndis") || d.contains("rndis") || d.contains("apple mobile device") || d.contains("iphone") { "phone" } else if d.contains("bluetooth") { "bluetooth" } else if c.kind == 243 || c.kind == 244 { "mobile" } else if c.kind == 71 { if hot { "hotspot" } else { "wifi" } } else { "cable" };
        let mut l = Link { id: c.id, name: c.name, kind, desc: c.desc, ip, gateway, index: c.index, mtu: c.mtu, signal: -1, rate: c.speed, metric: c.metric, ..Default::default() }; if c.kind == 71 { wifi::fill(&mut l); } Some(l)
    }).collect(); l.sort_by_key(|l| l.index); l
}
/// the card V2Link's own direct sockets should use: the main one if it was chosen, otherwise the one Windows prefers; 0 when there is none
pub fn main_index() -> u32 { let l = all(); let m = MAIN.lock().unwrap().clone(); l.iter().find(|x| x.id == m).or_else(|| l.iter().min_by_key(|x| x.metric)).map_or(0, |x| x.index) }
pub fn set_main(id: &str) { *MAIN.lock().unwrap() = id.into(); }
fn find(id: &str) -> Res<Link> { all().into_iter().find(|l| l.id == id).ok_or("This connection is gone.".into()) }

// ---------- keeping an eye on them ----------
#[derive(Clone)] pub struct Stat { last: VecDeque<(bool, i64)>, tcp: VecDeque<bool>, bad: u32, good: u32, pub up: bool, pub count: u32, pub ms: Option<i64>, pub loss: i64, pub jitter: i64, /** percent of new connections that got no answer */ pub refused: i64 }
impl Default for Stat { fn default() -> Stat { Stat { last: VecDeque::new(), tcp: VecDeque::new(), bad: 0, good: 0, up: true, count: 0, ms: None, loss: 0, jitter: 0, refused: 0 } } }
static STATS: Mutex<Option<HashMap<String, Stat>>> = Mutex::new(None); static EVERY: AtomicU64 = AtomicU64::new(0); static SEEN: Mutex<String> = Mutex::new(String::new());
pub fn stats() -> HashMap<String, Stat> { STATS.lock().unwrap().clone().unwrap_or_default() }
/// something about the connections changed
pub fn news() { timer::later("links-news", 60, || { road::refresh(); crate::boost::news(); }); }
const FAR: [Ipv4Addr; 3] = [Ipv4Addr::new(1, 1, 1, 1), Ipv4Addr::new(8, 8, 8, 8), Ipv4Addr::new(9, 9, 9, 9)];
/// a cable plugged in, a Wi-Fi joined, a phone connected: Windows tells, so nothing has to be asked for that
pub fn listen() {
    fn key() -> String { all().iter().map(|l| format!("{}{}", l.id, l.ip)).collect::<Vec<_>>().join(",") } static CARDS: Mutex<String> = Mutex::new(String::new()); *CARDS.lock().unwrap() = key(); fn look() { let k = key(); if std::mem::replace(&mut *CARDS.lock().unwrap(), k.clone()) != k { news(); } }
    unsafe extern "system" fn told(_: *const std::ffi::c_void, _: *const MIB_UNICASTIPADDRESS_ROW, _: MIB_NOTIFICATION_TYPE) { timer::later("cards", 1600, look); } let mut h = windows::Win32::Foundation::HANDLE::default(); unsafe { let _ = NotifyUnicastIpAddressChange(AF_INET, Some(told), None, 0, &mut h); } // after the last of several changes
}
/// checks every connection every few seconds, so V2Link can leave one that stops working and come back to it later. 0: no more
pub fn watch(every: u64) { let old = EVERY.swap(every, Relaxed); if every == 0 { *STATS.lock().unwrap() = None; return; } if old == 0 { timer::every("links", 200, || { let e = EVERY.load(Relaxed); if e == 0 { return 0; } tick(); (e * 1000).clamp(2000, 60_000) }); } }
fn sum(l: impl Iterator<Item = (bool, i64)> + Clone) -> (Option<i64>, i64, i64) { let n = l.clone().count() as i64; let ok: Vec<i64> = l.filter(|x| x.0).map(|x| x.1).collect(); let mut s = ok.clone(); s.sort(); (s.get(s.len() / 2).copied(), if n == 0 { 0 } else { ((n - s.len() as i64) * 100 + n / 2) / n }, if ok.len() > 1 { ok.windows(2).map(|w| (w[0] - w[1]).abs()).sum::<i64>() / (ok.len() as i64 - 1) } else { 0 }) }
fn tick() {
    let l = all(); let mut changed = false; let r: Vec<(String, Vec<Echo>, bool)> = std::thread::scope(|s| { let t: Vec<_> = l.iter().map(|l| s.spawn(move || { let me: Ipv4Addr = l.ip.parse().unwrap_or(Ipv4Addr::UNSPECIFIED); let i = stats().get(&l.id).map_or(0, |s| s.count) as usize % 2; std::thread::scope(|q| { let c = q.spawn(move || knock(FAR[i], 443, l.index, 2500) == Some(true)); let p: Vec<_> = FAR.iter().enumerate().map(|(k, f)| q.spawn(move || { nap(170 * k as u64); ping(me, *f, 1800, 32, false, 128) })).collect(); /* one after the other: some lines only let one of several pings through that leave in the same moment */ (l.id.clone(), p.into_iter().filter_map(|p| p.join().ok()).collect(), c.join().unwrap_or(false)) }) })).collect(); t.into_iter().filter_map(|t| t.join().ok()).collect() }); // a line can answer every ping and still drop new connections (mobile networks do), so one of those is tried as well
    { let mut g = STATS.lock().unwrap(); if EVERY.load(Relaxed) == 0 { return; } let m = g.get_or_insert_default(); m.retain(|k, _| l.iter().any(|l| l.id == *k)); for (id, e, tcp) in r { let alive = tcp || e.iter().any(|x| x.ok) || road::hears(&id, 7000); let s = m.entry(id).or_default(); for x in e { s.last.push_back((x.ok, x.ms)); if s.last.len() > 24 { s.last.pop_front(); } } let (ms, loss, jitter) = sum(s.last.iter().copied()); s.ms = ms; s.loss = loss; s.jitter = jitter; s.count += 1; s.tcp.push_back(tcp); if s.tcp.len() > 12 { s.tcp.pop_front(); } s.refused = (s.tcp.iter().filter(|x| !**x).count() * 100 / s.tcp.len()) as i64;
        if alive { s.good += 1; s.bad = 0; if !s.up && s.good >= 4 { s.up = true; changed = true; } } else { s.bad += 1; s.good = 0; if s.up && s.bad >= 3 { s.up = false; changed = true; } } } } // behind a big upload no ping comes back for many seconds; the line is full then, not dead
    let k = l.iter().map(|l| l.id.as_str()).collect::<Vec<_>>().join("|"); if std::mem::replace(&mut *SEEN.lock().unwrap(), k.clone()) != k { changed = true; } if changed { let st = stats(); log(format!("Internet connections: {}", l.iter().map(|l| format!("{}{}", l.name, if st.get(&l.id).map_or(false, |s| !s.up) { " (down)" } else { "" })).collect::<Vec<_>>().join(", "))); news(); }
}

// ---------- measuring one of them ----------
#[derive(Clone, Copy, Default, Debug)] pub struct Quality { /** ms, lost %, wobble */ pub net: (Option<i64>, i64, i64), pub router: (Option<i64>, i64, i64), pub tcp: (Option<i64>, i64, i64) }
/// router, internet and new connections, all through this one card
pub fn quality(id: &str, count: usize) -> Res<Quality> {
    let l = find(id)?; let me: Ipv4Addr = l.ip.parse().map_err(|_| "No address")?; let gw: Ipv4Addr = l.gateway.parse().map_err(|_| "No router")?; let far: Mutex<Vec<(bool, i64)>> = Mutex::default(); let tcp: Mutex<Vec<(bool, i64)>> = Mutex::default(); let mut near = vec![];
    std::thread::scope(|s| { s.spawn(|| std::thread::scope(|q| for i in 0..count { let far = &far; q.spawn(move || { let e = ping(me, FAR[i % 3], 1500, 32, false, 128); far.lock().unwrap().push((e.ok, e.ms)); }); nap(120); })); s.spawn(|| std::thread::scope(|q| for i in 0..8 { let (tcp, x) = (&tcp, l.index); q.spawn(move || { let t = Instant::now(); let ok = knock(FAR[i % 2], 443, x, 3000) == Some(true); tcp.lock().unwrap().push((ok, t.elapsed().as_millis() as i64)); }); nap(200); })); for _ in 0..8 { let e = ping(me, gw, 1000, 32, false, 128); near.push((e.ok, e.ms)); nap(100); } }); let (f, t) = (far.into_inner().unwrap(), tcp.into_inner().unwrap()); Ok(Quality { net: sum(f.into_iter()), router: sum(near.into_iter()), tcp: sum(t.into_iter()) })
}
/// an address for a name, asked through this card. A filtered answer is replaced by one from encrypted DNS
fn resolve(l: &Link, host: &str) -> Res<Ipv4Addr> {
    let good = |x: &String| x.parse::<Ipv4Addr>().ok().filter(|_| !dns::is_fake(x)); if let Some(a) = dns::resolve(host, 3000).unwrap_or_default().iter().find_map(good) { return Ok(a); }
    for (ip, name, path) in [("1.1.1.1", "cloudflare-dns.com", "/dns-query"), ("1.0.0.1", "cloudflare-dns.com", "/dns-query"), ("8.8.8.8", "dns.google", "/resolve")] { let r = (|| -> Option<Ipv4Addr> { let mut t = safe(l, ip.parse().ok()?, name)?; t.write_all(format!("GET {path}?name={host}&type=A HTTP/1.1\r\nHost: {name}\r\nAccept: application/dns-json\r\nConnection: close\r\n\r\n").as_bytes()).ok()?; let mut b = vec![]; let _ = t.read_to_end(&mut b); let s = String::from_utf8_lossy(&b).into_owned(); s.split("\"data\"").skip(1).filter_map(|p| p.split('"').nth(1)).find_map(|x| good(&x.to_string())) })(); if let Some(a) = r { return Ok(a); } } Err(format!("The name {host} could not be looked up on this connection."))
}
fn safe(l: &Link, ip: Ipv4Addr, name: &str) -> Option<Tls> { let s = dial_card(ip, 443, l.index, 5000)??; let t = std::time::Duration::from_secs(8); let _ = s.set_read_timeout(Some(t)); let _ = s.set_write_timeout(Some(t)); Tls::new(s, name, true, true).ok() }
#[derive(Clone, Copy, Default, Debug)] pub struct Speed { pub mbps: f64, pub idle: Option<i64>, pub loaded: Option<i64>, pub lost: i64 }
fn mbps(b: u64, s: f64) -> f64 { if s <= 0.0 { 0.0 } else { (b as f64 * 8.0 / s / 1e5).round() / 10.0 } }
/// Several downloads (or uploads) at once through this card, with the ping under load. limit: the most bytes to use, for mobile data
pub fn speed(id: &str, up: bool, seconds: f64, limit: u64, news: impl Fn(f64)) -> Res<Speed> {
    const HOST: &str = "speed.cloudflare.com"; let l = find(id)?; let me: Ipv4Addr = l.ip.parse().map_err(|_| "No address")?; let ip = resolve(&l, HOST)?; let idle: Vec<(bool, i64)> = FAR.iter().map(|f| { let e = ping(me, *f, 1200, 32, false, 128); (e.ok, e.ms) }).collect(); let (total, stop, open) = (AtomicU64::new(0), AtomicBool::new(false), AtomicU64::new(4)); let start: Mutex<Option<Instant>> = Mutex::new(None); let load: Mutex<Vec<(bool, i64)>> = Mutex::default(); let mut out = Speed::default(); let part = limit / 4; let mut warm = (0u64, 0.0);
    std::thread::scope(|s| {
        for _ in 0..4 { let (total, stop, open, start, l) = (&total, &stop, &open, &start, &l); s.spawn(move || { let _ = (|| -> Option<()> { let mut t = safe(l, ip, HOST)?; let _ = t.socket().set_read_timeout(Some(std::time::Duration::from_secs(3))); start.lock().unwrap().get_or_insert_with(Instant::now); if up { t.write_all(format!("POST /__up HTTP/1.1\r\nHost: {HOST}\r\nContent-Length: {part}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n").as_bytes()).ok()?; let n = super::pipe::noise(); let mut sent = 0; while sent < part && !stop.load(Relaxed) { let k = (part - sent).min(16384) as usize; t.write_all(&n[..k]).ok()?; sent += k as u64; total.fetch_add(k as u64, Relaxed); } } else { t.write_all(format!("GET /__down?bytes={part} HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n\r\n").as_bytes()).ok()?; let mut b = vec![0u8; 65536]; while !stop.load(Relaxed) { let n = t.read(&mut b).ok()?; if n == 0 { break; } total.fetch_add(n as u64, Relaxed); } } Some(()) })(); open.fetch_sub(1, Relaxed); }); }
        let begun = Instant::now(); let mut k = 0; loop { nap(250); let at = start.lock().unwrap().map_or(0.0, |t| t.elapsed().as_secs_f64()); let b = total.load(Relaxed); if at > 0.8 && warm.0 == 0 { warm = (b.max(1), at); } if at > 0.5 { let (to, load) = (FAR[k % 2], &load); k += 1; s.spawn(move || { let e = ping(me, to, 2500, 32, false, 128); load.lock().unwrap().push((e.ok, e.ms)); }); } if at > 0.0 { news(mbps(b, at)); } if at >= seconds || open.load(Relaxed) == 0 || begun.elapsed().as_secs_f64() > seconds + 9.0 { stop.store(true, Relaxed); out.mbps = if warm.0 > 1 && at - warm.1 > 0.6 { mbps(b - warm.0, at - warm.1) } else { mbps(b, at) }; return; } }
    }); if total.load(Relaxed) < 20_000 { return Err("Nothing came through on this connection.".into()); } let l = load.into_inner().unwrap(); let q = sum(l.into_iter()); out.idle = sum(idle.into_iter()).0; out.loaded = q.0; out.lost = q.1; Ok(out)
}
/// the largest packet that gets through this connection in one piece → (that, what the card uses)
pub fn path_mtu(id: &str) -> Res<(u32, u32)> {
    let l = find(id)?; let me: Ipv4Addr = l.ip.parse().map_err(|_| "No address")?; let to = FAR.iter().find(|f| (0..2).any(|_| ping(me, **f, 1500, 32, true, 128).ok)).ok_or("This connection doesn’t answer pings, so its packet size can’t be measured.")?; let fits = |m: u32| { for i in 0..3 { let e = ping(me, *to, 1500, m as usize - 28, true, 128); if e.ok { return true; } if e.status == 11009 || e.status == 11010 && i == 2 { return false; } } false }; // 11009: too big
    let (mut lo, mut hi) = (1280, l.mtu.clamp(1280, 1500)); if fits(hi) { lo = hi; } else { if !fits(lo) { lo = 1200; } while hi - lo > 1 { let m = (lo + hi) / 2; if fits(m) { lo = m; } else { hi = m; } } } Ok((lo, l.mtu))
}

// ---------- what Windows uses first, packet size, metered: all of it can be undone ----------
fn file() -> std::path::PathBuf { sys::paths().data.join("links.json") }
fn saved() -> Value { std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()).filter(|v: &Value| v.is_object()).unwrap_or(json!({})) }
pub fn changed() -> bool { saved().as_object().map_or(false, |m| !m.is_empty()) }
fn remember(k: &str, old: Value) { let mut d = saved(); let m = d.as_object_mut().unwrap(); if !m.contains_key(k) { m.insert(k.into(), old); let _ = write_atomic(&file(), &d.to_string()); } }
fn forget(k: &str) { let mut d = saved(); let m = d.as_object_mut().unwrap(); if m.shift_remove(k).is_some() { if m.is_empty() { let _ = std::fs::remove_file(file()); } else { let _ = write_atomic(&file(), &d.to_string()); } } }
fn need() -> Res<()> { if is_admin() { Ok(()) } else { Err("This needs administrator rights.".into()) } }
fn netsh(a: &[&str]) -> bool { let mut c = sys::cmd("netsh.exe"); c.args(a); sys::run(c, 8000).map_or(false, |r| r.0 == 0) }
/// makes Windows prefer this connection for everything outside V2Link too. "": Windows decides again
pub fn prefer(id: &str) -> Res<()> {
    need()?; if id.is_empty() { for (k, v) in saved().as_object().unwrap() { let Some(g) = k.strip_prefix("metric:") else { continue }; if let Ok(l) = find(g) { let n = number(v).unwrap_or(0.0) as i64; netsh(&["interface", "ipv4", "set", "interface", &format!("interface={}", l.index), &format!("metric={}", if n > 0 { n.to_string() } else { "automatic".into() })]); } forget(k); } return Ok(()); }
    for l in all() { let old = sys::reg_num(HKLM, &format!(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{}", l.id), "InterfaceMetric").unwrap_or(0); remember(&format!("metric:{}", l.id), old.into()); if !netsh(&["interface", "ipv4", "set", "interface", &format!("interface={}", l.index), &format!("metric={}", if l.id == id { 5 } else { 60 + l.index % 30 })]) { return Err("Windows did not accept the change.".into()); } } log(format!("Main internet connection: {}", find(id)?.name)); Ok(())
}
pub fn set_mtu(id: &str, mtu: u32) -> Res<()> { need()?; let l = find(id)?; if !(1200..=1500).contains(&mtu) { return Err("Use a packet size from 1200 to 1500.".into()); } remember(&format!("mtu:{}", l.id), l.mtu.into()); if netsh(&["interface", "ipv4", "set", "subinterface", &format!("interface={}", l.index), &format!("mtu={mtu}"), "store=persistent"]) { Ok(()) } else { Err("Windows did not accept the change.".into()) } }
fn cost(id: &str) -> String { format!(r"SOFTWARE\Microsoft\DusmSvc\Profiles\{id}\*") }
pub fn metered(id: &str) -> bool { sys::reg_num(HKLM, &cost(id), "UserCost") == Some(2) }
/// Windows holds updates, OneDrive and Store downloads back on a metered connection: right for a phone
pub fn set_metered(id: &str, on: bool) -> Res<()> { need()?; sys::reg_set_num(HKLM, &cost(&find(id)?.id), "UserCost", if on { 2 } else { 0 })?; go(|| { let mut c = sys::cmd("net.exe"); c.args(["stop", "DusmSvc", "/y"]); let _ = sys::run(c, 9000); for _ in 0..4 { let mut c = sys::cmd("net.exe"); c.args(["start", "DusmSvc"]); if sys::run(c, 9000).map_or(false, |r| r.0 == 0 || r.1.contains("2182")) { return; } nap(700); } }); Ok(()) } // the service that keeps this setting reads it when it starts
