//! Questions about the network: pings, the way to a host, the devices at home, the clock, IPv6, which networks this PC is on.
use super::http::{self, Ask};
use super::sys::*;
use super::{dns, geoip, links, names, setup::com, tls};
use crate::logic::parser::Res;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::NetworkListManager::*;
use windows::Win32::System::Com::*;

#[derive(Clone, Copy, Default, Debug)] pub struct Echo { pub ok: bool, pub ms: i64, pub status: u32, pub from: Option<Ipv4Addr> }
/// One ping that leaves through the card owning the address `me`. whole: the packet may not be cut (to find the largest size)
pub fn ping(me: Ipv4Addr, to: Ipv4Addr, ms: u32, size: usize, whole: bool, ttl: u8) -> Echo {
    unsafe { let Ok(h) = IcmpCreateFile() else { return Echo::default() }; let o = IP_OPTION_INFORMATION { Ttl: ttl, Tos: 0, Flags: if whole { 2 } else { 0 }, OptionsSize: 0, OptionsData: std::ptr::null_mut() }; let data: Vec<u8> = (0..size).map(|i| b'a' + (i % 23) as u8).collect(); /* the letters Windows' own ping sends: some networks throw anything else away */ let mut b = vec![0u64; (size + 160) / 8 + 1]; let n = IcmpSendEcho2Ex(h, None, None, None, u32::from_ne_bytes(me.octets()), u32::from_ne_bytes(to.octets()), data.as_ptr() as *const _, size as u16, Some(&o), b.as_mut_ptr() as *mut _, (b.len() * 8) as u32, ms); let e = windows::Win32::Foundation::GetLastError().0; let _ = IcmpCloseHandle(h); if n == 0 { return Echo { status: e, ..Default::default() }; } let r = &*(b.as_ptr() as *const ICMP_ECHO_REPLY); Echo { ok: r.Status == 0, ms: r.RoundTripTime as i64, status: r.Status, from: Some(Ipv4Addr::from(r.Address.to_ne_bytes())) } }
}
/// the address of the card that carries the internet
pub fn me() -> Res<(Ipv4Addr, u32)> { let i = links::main_index(); links::cards().into_iter().find(|c| c.index == i && i != 0).and_then(|c| c.ips.iter().find_map(|x| x.parse::<Ipv4Addr>().ok()).map(|a| (a, i))).ok_or("No internet connection.".into()) }
fn find(host: &str) -> Res<Ipv4Addr> { if let Ok(a) = host.trim().parse() { return Ok(a); } dns::resolve(host.trim(), 4000).unwrap_or_default().iter().find_map(|x| x.parse().ok()).ok_or("The name was not found.".into()) }
/// One ping over the main connection, without the VPN. Hosts that ignore pings are asked for a connection on port 443 instead
pub fn ping_host(host: &str, tcp: bool) -> Res<Option<i64>> { let to = find(host)?; let (a, i) = me()?; if !tcp { let e = ping(a, to, 1800, 32, false, 128); return Ok(e.ok.then_some(e.ms)); } let t = Instant::now(); Ok(match knock(to, 443, i, 1800) { Some(_) => Some(t.elapsed().as_millis() as i64), None => None }) }
/// a TCP connection over one card: Some(true) open, Some(false) refused, None no answer
pub fn knock(to: Ipv4Addr, port: u16, card: u32, ms: u64) -> Option<bool> { dial_card(to, port, card, ms).map(|s| s.is_some()) }
/// the connection itself; Some(None): refused
pub fn dial_card(to: Ipv4Addr, port: u16, card: u32, ms: u64) -> Option<Option<TcpStream>> {
    use std::os::windows::io::FromRawSocket; use windows::Win32::Networking::WinSock::*; unsafe {
        let s = WSASocketW(AF_INET.0 as i32, SOCK_STREAM.0, IPPROTO_TCP.0, None, 0, WSA_FLAG_OVERLAPPED).ok()?; let t = TcpStream::from_raw_socket(s.0 as _); links::pin(&t, card); let _ = t.set_nonblocking(true); let a = SOCKADDR_IN { sin_family: AF_INET, sin_port: port.to_be(), sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(to.octets()) } }, ..Default::default() }; connect(s, &a as *const _ as *const SOCKADDR, size_of::<SOCKADDR_IN>() as i32);
        let mut p = [WSAPOLLFD { fd: s, events: POLLOUT, revents: Default::default() }]; let n = WSAPoll(p.as_mut_ptr(), 1, ms as i32); if n <= 0 { return None; } if p[0].revents.0 & (POLLERR.0 | POLLHUP.0) != 0 { return Some(None); } let _ = t.set_nonblocking(false); let _ = t.set_nodelay(true); Some(Some(t)) }
}

#[derive(Clone, Default)] pub struct Hop { pub n: usize, pub ip: String, pub name: String, pub cc: String, pub ms: Option<i64> }
/// every router on the way: all distances at once, three packets each → (hops, whether the host itself answered)
pub fn trace(host: &str) -> Res<(Vec<Hop>, bool)> {
    let to = find(host)?; let (a, _) = me()?; let l: Mutex<Vec<Vec<Echo>>> = Mutex::new(vec![vec![]; 31]); std::thread::scope(|s| for t in 1..=30u8 { for k in 0..3u64 { let l = &l; let _ = std::thread::Builder::new().stack_size(128 << 10).spawn_scoped(s, move || { nap((k * 30 + t as u64) * 16); let e = ping(a, to, 1500, 32, false, t); l.lock().unwrap()[t as usize].push(e); }); } }); let l = l.into_inner().unwrap();
    let good = |e: &Echo| e.ok || e.status == 11013; let last = (1..31).find(|t| l[*t].iter().any(|e| e.ok)).or((1..31).rev().find(|t| l[*t].iter().any(|e| e.status == 11013))).unwrap_or(0); let at = |t: usize| l[t].iter().filter(|e| good(e)).find_map(|e| e.from).map(|x| x.to_string()).unwrap_or_default(); let ips: Vec<String> = (1..=last).map(at).filter(|x| !x.is_empty()).collect(); let n = names::many(&ips, false);
    Ok(((1..=last).map(|t| { let ip = at(t); Hop { n: t, name: n.get(&ip).cloned().unwrap_or_default(), cc: if ip.is_empty() { String::new() } else { geoip::of(&ip) }, ms: l[t].iter().filter(|e| good(e)).map(|e| e.ms).min(), ip } }).collect(), last > 0 && l[last].iter().any(|e| e.ok)))
}

// ---------- devices ----------
#[derive(Clone, Default)] pub struct Device { pub ip: String, pub mac: String, pub name: String, pub kind: String, pub me: bool }
const SIGNS: [(u16, &str); 13] = [(62078, "iPhone or iPad"), (8009, "Chromecast or Android TV"), (9100, "Printer"), (631, "Printer"), (554, "Camera"), (445, "Windows PC or storage"), (3389, "Windows PC"), (548, "Mac or storage"), (22, "Linux device"), (1400, "Speaker"), (5555, "Android device"), (80, "Device with a web page"), (443, "Device with a web page")];
/// everything on the home network of this PC. news: 0 to 1
pub fn devices(news: impl Fn(f32) + Sync) -> Res<Vec<Device>> {
    let c = { let l: Vec<links::Card> = links::cards().into_iter().filter(|c| c.up && c.gateway && !c.virt && !c.name.starts_with("V2Link")).collect(); let phone = |c: &links::Card| { let d = c.desc.to_lowercase(); d.contains("ndis") || d.contains("apple") }; l.iter().find(|c| !phone(c)).or(l.first()).cloned().ok_or("No network.")? }; let me: Ipv4Addr = c.ips.iter().find_map(|x| x.parse().ok()).ok_or("No network.")?; let gw = c.gateways.iter().find(|g| g.contains('.')).cloned().unwrap_or_default(); let net = u32::from(me) & 0xffff_ff00;
    let u = UdpSocket::bind((me, 0)).map_err(|e| e.to_string())?; links::pin(&u, c.index); for round in 0..2 { for i in 1..255u32 { let _ = u.send_to(&[0], (Ipv4Addr::from(net + i), 137)); if i % 32 == 0 { nap(40); news((round * 254 + i) as f32 / 508.0 * 0.6); } } nap(700); } // a packet to each address makes Windows ask who has it; whoever answers appears in its table
    let mut l: Vec<(u32, Device, bool, bool)> = vec![]; unsafe { let mut n = 0u32; GetIpNetTable(None, &mut n, true); let mut b = vec![0u32; n as usize / 4 + 1024]; n = b.len() as u32 * 4; if GetIpNetTable(Some(b.as_mut_ptr() as *mut _), &mut n, true) == 0 { let t = b.as_ptr() as *const MIB_IPNETTABLE; for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { if r.dwIndex != c.index || r.dwPhysAddrLen != 6 || r.Anonymous.dwType == 2 { continue; } let ip = u32::from_be(r.dwAddr); let m = &r.bPhysAddr[..6]; if ip & 0xffff_ff00 != net || ip == net + 255 || m.iter().all(|x| *x == 0) || m.iter().all(|x| *x == 255) { continue; } let ip4 = Ipv4Addr::from(ip).to_string(); l.push((ip - net, Device { mac: m.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(":"), ip: ip4.clone(), ..Default::default() }, ip4 == gw, m[0] & 2 != 0)); } } }
    news(0.7); std::thread::scope(|s| for (_, d, router, hidden) in l.iter_mut() { let i = c.index; s.spawn(move || { let ip: Ipv4Addr = d.ip.parse().unwrap(); d.name = host_name(ip, 1500); let open: Mutex<Vec<usize>> = Mutex::default(); std::thread::scope(|q| for (k, (p, _)) in SIGNS.iter().enumerate() { let open = &open; let _ = std::thread::Builder::new().stack_size(128 << 10).spawn_scoped(q, move || if knock(ip, *p, i, 700) == Some(true) { open.lock().unwrap().push(k) }); }); let k = open.into_inner().unwrap().into_iter().min(); d.kind = if *router { "Router" } else if let Some(k) = k { SIGNS[k].1 } else if *hidden { "Phone or tablet" } else { "Device" }.into(); }); });
    l.push((u32::from(me) - net, Device { ip: me.to_string(), name: std::env::var("COMPUTERNAME").unwrap_or_default(), kind: "This PC".into(), me: true, ..Default::default() }, false, false)); l.sort_by_key(|x| x.0); news(1.0); Ok(l.into_iter().map(|x| x.1).collect())
}
fn host_name(ip: Ipv4Addr, ms: u64) -> String { let (t, r) = std::sync::mpsc::channel(); go(move || { use windows::Win32::Networking::WinSock::*; let a = SOCKADDR_IN { sin_family: AF_INET, sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(ip.octets()) } }, ..Default::default() }; let mut b = [0u16; 256]; let e = unsafe { GetNameInfoW(&a as *const _ as *const SOCKADDR, socklen_t(size_of::<SOCKADDR_IN>() as i32), Some(&mut b), None, 8) }; let _ = t.send(if e == 0 { from_wide(&b) } else { String::new() }); }); r.recv_timeout(Duration::from_millis(ms)).unwrap_or_default() }

// ---------- the rest ----------
/// the networks Windows says this PC is on
pub fn networks() -> Vec<String> { com(|| unsafe { let mut l = vec![]; let Ok(m) = CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL) else { return l }; let Ok(e) = m.GetNetworks(NLM_ENUM_NETWORK_CONNECTED) else { return l }; loop { let mut v = [None]; let mut n = 0; if e.Next(&mut v, Some(&mut n)).is_err() || n == 0 { break; } if let Some(x) = &v[0] { if let Ok(n) = x.GetName() { let n = String::from_utf16_lossy(&n); if n != "V2Link" && n != "V2Link Network" && !n.starts_with("Tailscale") { l.push(n); } } } } l }) }
/// How far this PC's clock is off, in seconds. Encrypted connections fail when it is more than a minute or two
pub fn clock(proxy: i64) -> Option<i64> { for u in ["http://www.gstatic.com/generate_204", "http://cp.cloudflare.com/generate_204"] { let a = crate::logic::common::now(); if let Ok(r) = http::ask(u, Ask { proxy, ms: 8000, ..Default::default() }) { let b = crate::logic::common::now(); if let Some(d) = r.header("date").and_then(|d| http_date(&d)) { return Some(((a + (b - a) / 2) as f64 / 1000.0 - d as f64).round() as i64); } } } None }
/// "Sat, 26 Dec 2026 11:00:00 GMT" → seconds since 1970
fn http_date(s: &str) -> Option<i64> { let v: Vec<&str> = s.split([' ', ':']).collect(); if v.len() < 7 { return None; } let m = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|x| *x == v[2])? as i64 + 1; let (d, y): (i64, i64) = (v[1].parse().ok()?, v[3].parse().ok()?); let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) }; let era = y2.div_euclid(400); let yoe = y2 - era * 400; let doe = yoe * 365 + yoe / 4 - yoe / 100 + (153 * m2 + 2) / 5 + d - 1; let days = era * 146097 + doe - 719468; Some(days * 86400 + v[4].parse::<i64>().ok()? * 3600 + v[5].parse::<i64>().ok()? * 60 + v[6].parse::<i64>().ok()?) }
/// is there a way out over IPv6 that doesn’t go through the VPN?
pub fn six_out() -> bool { let a = SocketAddr::new(IpAddr::V6("2606:4700:4700::1111".parse().unwrap()), 443); TcpStream::connect_timeout(&a, Duration::from_secs(3)).map_or(false, |s| s.local_addr().map_or(true, |l| !l.ip().to_string().starts_with("fdfe:dcba:9876"))) }

#[derive(Clone, Default, Debug)] pub struct Probe { pub ok: bool, pub status: u32, pub ms: i64, pub error: String }
/// one request: status, time, and what went wrong
pub fn probe(url: &str, proxy: i64, ms: u32) -> Probe { let t = Instant::now(); let r = http::ask(url, Ask { proxy, ms, agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) V2Link", stay: true, brief: true, ..Default::default() }); let took = t.elapsed().as_millis() as i64; match r { Ok(r) if proxy > 0 && r.status == 503 && r.header("server").is_none() => Probe { status: 503, ms: took, error: "V2Link could not reach the site".into(), ok: false }, Ok(r) => Probe { ok: true, status: r.status, ms: took, error: String::new() }, Err(e) => Probe { ms: took, error: match e.as_str() { "The connection was closed" => "Connection reset (filtered)".into(), "The secure connection failed" => "Wrong certificate (intercepted)".into(), "The server took too long to answer" => "Timed out".into(), "The address could not be found" => "Name not found".into(), _ => e }, ..Default::default() } } }
/// does something come back through this port? None: nothing, and `direct` says whether the internet itself is there
pub fn health(port: i64, direct: i64, ms: u32) -> (Option<i64>, bool) { let one = |p: i64| { let t = Instant::now(); http::ask("https://www.gstatic.com/generate_204", Ask { proxy: p, ms, ..Default::default() }).ok().filter(|r| r.status < 500).map(|_| t.elapsed().as_millis() as i64) }; match one(port) { Some(v) => (Some(v), true), None => (None, direct > 0 && one(direct).is_some()) } }
#[allow(dead_code)] fn _t() { let _ = tls::dial; }
