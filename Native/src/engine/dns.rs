//! Names and addresses: asking a DNS server directly, seeing filtered answers, and Windows' own DNS setting.
use super::sys::*;
use super::{http, links};
use crate::logic::common::rnd;
use crate::logic::json::*;
use crate::logic::parser::Res;
use crate::logic::text::b64encode;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub fn query(name: &str, id: u16, kind: u16) -> Res<Vec<u8>> {
    let mut q = vec![(id >> 8) as u8, id as u8, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0]; for l in name.trim().trim_end_matches('.').split('.') { if l.is_empty() || l.len() > 63 { return Err("Invalid domain name".into()); } q.push(l.len() as u8); q.extend(l.as_bytes()); } q.extend([0, (kind >> 8) as u8, kind as u8, 0, 1]); Ok(q)
}
fn skip(r: &[u8], mut p: usize) -> Option<usize> { loop { let l = *r.get(p)?; if l == 0 { return Some(p + 1); } if l & 0xC0 == 0xC0 { return Some(p + 2); } p += l as usize + 1; } }
/// the addresses of an answer, and its code (0 = fine, 3 = there is no such name)
pub fn answer(r: &[u8]) -> (Vec<String>, u8) {
    let mut l = vec![]; if r.len() < 12 { return (l, 2); } let code = r[3] & 15; let n = |i: usize| (r[i] as usize) << 8 | r[i + 1] as usize; let mut read = || -> Option<()> {
        let mut p = 12; for _ in 0..n(4) { p = skip(r, p)? + 4; } for _ in 0..n(6) { p = skip(r, p)?; if p + 10 > r.len() { return None; } let (kind, len) = (n(p), n(p + 8)); p += 10; let d = r.get(p..p + len)?; if kind == 1 && len == 4 { l.push(IpAddr::from([d[0], d[1], d[2], d[3]]).to_string()); } else if kind == 28 && len == 16 { l.push(IpAddr::from(<[u8; 16]>::try_from(d).ok()?).to_string()); } p += len; } Some(()) }; read(); (l, code)
}
/// Some countries' filters answer with a private address; any private address for a public name is a fake one
pub fn is_fake(ip: &str) -> bool { crate::logic::common::ip4(ip).map_or(false, |n| { let (a, b) = (n >> 24, n >> 16 & 255); a == 10 || a == 127 || a == 0 || a == 192 && b == 168 || a == 172 && (16..32).contains(&b) }) }

/// card: straight out of the network card, past a VPN that may be on
fn udp(server: &str, q: &[u8], ms: u64, card: bool) -> Res<Vec<u8>> {
    let s = server.strip_prefix("udp://").unwrap_or(server); let at: SocketAddr = s.parse::<SocketAddr>().or_else(|_| s.trim_matches(['[', ']']).parse::<IpAddr>().map(|i| SocketAddr::new(i, 53))).map_err(|_| "Not an IP address")?;
    let u = UdpSocket::bind(if at.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).map_err(|e| e.to_string())?; if card { links::pin(&u, links::main_index()); } let e = |e: std::io::Error| e.to_string(); u.connect(at).map_err(e)?; u.set_read_timeout(Some(Duration::from_millis((ms / 2).max(100)))).map_err(e)?; let mut b = [0u8; 4096];
    for _ in 0..2 { u.send(q).map_err(e)?; if let Ok(n) = u.recv(&mut b) { return Ok(b[..n].to_vec()); } } Err("No answer".into())
}
fn doh(url: &str, q: &[u8], ms: u32, proxy: i64) -> Res<Vec<u8>> { let d = b64encode(q).trim_end_matches('=').replace('+', "-").replace('/', "_"); let r = http::ask(&format!("{url}{}dns={d}", if url.contains('?') { "&" } else { "?" }), http::Ask { proxy, ms, head: "Accept: application/dns-message", ..Default::default() }).map_err(|_| "No answer")?; if r.status != 200 { return Err(format!("HTTP {}", r.status)); } Ok(r.body) }
/// Windows' own answer
pub fn resolve(host: &str, ms: u64) -> Option<Vec<String>> { let (t, r) = mpsc::channel(); let h = host.to_string(); go(move || { let l: Vec<String> = (h.as_str(), 0u16).to_socket_addrs().map(|a| a.map(|x| x.ip().to_string()).collect()).unwrap_or_default(); let _ = t.send(l); }); r.recv_timeout(Duration::from_millis(ms)).ok() }

#[derive(Clone, Default)] pub struct Ask { pub id: String, pub addr: String, pub card: bool, pub vpn: bool }
#[derive(Clone, Default, Debug)] pub struct Ans { pub ms: Option<i64>, pub ips: Vec<String>, pub fake: bool, pub error: Option<String>, pub busy: bool }
/// asks every one of these servers for the same name, side by side
pub fn test(list: Vec<Ask>, name: &str, ms: u64, proxy: i64) -> HashMap<String, Ans> {
    let (t, r) = mpsc::channel(); let n = list.len();
    for a in list {
        let (t, name) = (t.clone(), name.to_string());
        go(move || {
            let w = Instant::now(); let mut x = Ans::default(); let q = query(&name, rnd() as u16 | 1, 1);
            let ans = if matches!(a.addr.as_str(), "system" | "localhost") { match resolve(&name, ms) { Some(l) => { x.error = l.is_empty().then(|| "Name not found".into()); x.ips = l; } None => x.error = Some("No answer".into()) } None } else { Some(q.and_then(|q| if a.addr.starts_with("https://") { doh(&a.addr, &q, ms as u32, if a.vpn { proxy } else { 0 }) } else { udp(&a.addr, &q, ms, a.card) })) };
            match ans { Some(Ok(b)) => { let (l, code) = answer(&b); x.ips = l; match code { 0 => {} 3 => x.error = Some("Name not found".into()), c => x.error = Some(format!("Server refused (code {c})")) } } Some(Err(e)) => x.error = Some(e), None => {} }
            x.ms = Some(w.elapsed().as_millis() as i64); x.fake = x.ips.iter().any(|i| is_fake(i)); let _ = t.send((a.id, x));
        });
    }
    drop(t); let mut out = HashMap::new(); let end = Instant::now() + Duration::from_millis(ms + 4000); while out.len() < n { match r.recv_timeout(end.saturating_duration_since(Instant::now())) { Ok((k, v)) => { out.insert(k, v); } Err(_) => break } } out
}

// ---------- Windows' own DNS setting ----------
fn backup() -> std::path::PathBuf { paths().data.join("sysdns-backup.json") }
fn netsh(args: &[&str]) -> bool { let mut c = cmd("netsh.exe"); c.args(args); run(c, 15_000).map_or(false, |r| r.0 == 0) }
fn fixed(id: &str) -> String { reg_text(HKLM, &format!(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{id}"), "NameServer").unwrap_or_default().trim().to_string() }
#[derive(Clone, Default)] pub struct Adapter { pub name: String, pub id: String, pub dns: Vec<String>, pub manual: bool }
/// the connected network cards with the servers they ask
pub fn system() -> Vec<Adapter> { links::cards().into_iter().filter(|c| c.up && c.gateway && !c.virt && !c.name.starts_with("V2Link") && !c.desc.starts_with("V2Link")).map(|c| Adapter { manual: !fixed(&c.id).is_empty(), name: c.name, id: c.id, dns: c.dns.into_iter().filter(|d| !d.starts_with("fec0:")).collect() }).collect() }
fn set_one(name: &str, l: &[&str]) -> bool { let n = format!("name={}", name.replace('"', "")); if l.is_empty() { return netsh(&["interface", "ipv4", "set", "dnsservers", &n, "source=dhcp"]); } if !netsh(&["interface", "ipv4", "set", "dnsservers", &n, "source=static", &format!("address={}", l[0]), "register=primary", "validate=no"]) { return false; } for (i, a) in l.iter().enumerate().skip(1) { netsh(&["interface", "ipv4", "add", "dnsservers", &n, &format!("address={a}"), &format!("index={}", i + 1), "validate=no"]); } true }
const ADMIN: &str = "Changing Windows DNS needs administrator rights.";
/// remembers what was set by hand, so that it can come back
pub fn system_set(servers: &[String]) -> Res<()> {
    if !is_admin() { return Err(ADMIN.into()); } let l: Vec<&str> = servers.iter().map(|x| x.as_str()).filter(|x| crate::logic::common::ip4(x).is_some()).take(3).collect(); if l.is_empty() { return Err("Choose a DNS with IPv4 addresses".into()); }
    let mut b: Value = std::fs::read_to_string(backup()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({})); let mut done = 0; for a in system() { if b.get(&a.id).is_none() { b.as_object_mut().unwrap().insert(a.id.clone(), fixed(&a.id).into()); } if set_one(&a.name, &l) { done += 1; } } write_atomic(&backup(), &b.to_string())?; flush(); if done == 0 { Err("No connected network adapter could be changed".into()) } else { Ok(()) }
}
pub fn system_reset() -> Res<()> { if !is_admin() { return Err(ADMIN.into()); } let b: Value = std::fs::read_to_string(backup()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({})); for a in system() { let old = b.get(&a.id).map(say).unwrap_or_default(); let l: Vec<&str> = old.split([',', ' ']).filter(|x| !x.is_empty()).collect(); set_one(&a.name, &l); } let _ = std::fs::remove_file(backup()); flush(); Ok(()) }
pub fn flush() { windows::core::link!("dnsapi.dll" "system" fn DnsFlushResolverCache() -> i32); unsafe { DnsFlushResolverCache(); } }
