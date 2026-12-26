//! Which program talks to whom: Windows' own list of connections.
use super::programs::{self, is_own};
use super::sys::image;
use super::{geoip, traffic};
use crate::logic::text::file_name;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Mutex;
use std::time::Instant;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::*;

/// a table of Windows, whatever its size
fn table(f: impl Fn(Option<*mut std::ffi::c_void>, &mut u32) -> u32) -> Vec<u32> { let mut n = 0u32; f(None, &mut n); for _ in 0..4 { let mut b = vec![0u32; n as usize / 4 + 256]; n = b.len() as u32 * 4; if f(Some(b.as_mut_ptr() as *mut _), &mut n) == 0 { return b; } } vec![] }
fn port(p: u32) -> u16 { u16::from_be(p as u16) }
/// ports that some program listens on, with that program
pub fn listeners() -> Vec<(u16, u32)> {
    let mut l = vec![];
    unsafe {
        let b = table(|p, n| GetExtendedTcpTable(p, n, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0)); if !b.is_empty() { let t = b.as_ptr() as *const MIB_TCPTABLE_OWNER_PID; for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { l.push((port(r.dwLocalPort), r.dwOwningPid)); } }
        let b = table(|p, n| GetExtendedTcpTable(p, n, false, AF_INET6.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0)); if !b.is_empty() { let t = b.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID; for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { l.push((port(r.dwLocalPort), r.dwOwningPid)); } }
    }
    l
}
pub fn busy(p: u16) -> bool { listeners().iter().any(|x| x.0 == p) }

pub const LISTEN: u8 = 2; pub const ASKING: u8 = 3; pub const OPEN: u8 = 5;
#[derive(Clone, Copy)] pub struct Raw { pub tcp: bool, pub state: u8, pub la: IpAddr, pub lp: u16, pub ra: Option<IpAddr>, pub rp: u16, pub pid: u32 }
fn plain(a: IpAddr) -> IpAddr { match a { IpAddr::V6(x) => x.to_ipv4_mapped().map_or(a, IpAddr::V4), _ => a } }
pub fn snapshot() -> Vec<Raw> {
    let mut l = Vec::with_capacity(400); let v4 = |a: u32| IpAddr::V4(Ipv4Addr::from(u32::from_be(a))); let v6 = |a: &[u8; 16]| plain(IpAddr::V6(Ipv6Addr::from(*a)));
    unsafe {
        let b = table(|p, n| GetExtendedTcpTable(p, n, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0)); if !b.is_empty() { let t = b.as_ptr() as *const MIB_TCPTABLE_OWNER_PID; for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { let s = r.dwState as u8; l.push(Raw { tcp: true, state: s, la: v4(r.dwLocalAddr), lp: port(r.dwLocalPort), ra: (s != LISTEN).then(|| v4(r.dwRemoteAddr)), rp: port(r.dwRemotePort), pid: r.dwOwningPid }); } }
        let b = table(|p, n| GetExtendedTcpTable(p, n, false, AF_INET6.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0)); if !b.is_empty() { let t = b.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID; for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { let s = r.dwState as u8; l.push(Raw { tcp: true, state: s, la: v6(&r.ucLocalAddr), lp: port(r.dwLocalPort), ra: (s != LISTEN).then(|| v6(&r.ucRemoteAddr)), rp: port(r.dwRemotePort), pid: r.dwOwningPid }); } }
        let b = table(|p, n| GetExtendedUdpTable(p, n, false, AF_INET.0 as u32, UDP_TABLE_OWNER_PID, 0)); if !b.is_empty() { let t = b.as_ptr() as *const MIB_UDPTABLE_OWNER_PID; for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { l.push(Raw { tcp: false, state: 0, la: v4(r.dwLocalAddr), lp: port(r.dwLocalPort), ra: None, rp: 0, pid: r.dwOwningPid }); } }
        let b = table(|p, n| GetExtendedUdpTable(p, n, false, AF_INET6.0 as u32, UDP_TABLE_OWNER_PID, 0)); if !b.is_empty() { let t = b.as_ptr() as *const MIB_UDP6TABLE_OWNER_PID; for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { l.push(Raw { tcp: false, state: 0, la: v6(&r.ucLocalAddr), lp: port(r.dwLocalPort), ra: None, rp: 0, pid: r.dwOwningPid }); } }
    }
    l
}
/// where a process was started from; asked again after half a minute, because numbers are used again
pub fn path(pid: u32) -> String {
    static M: Mutex<Option<HashMap<u32, (String, Instant)>>> = Mutex::new(None); if pid == 0 { return String::new(); } if pid == 4 { return "System".into(); } if let Some((p, t)) = M.lock().unwrap().get_or_insert_default().get(&pid) { if t.elapsed().as_secs() < 30 { return p.clone(); } }
    let p = image(pid).or_else(|| programs::image_of(pid)).unwrap_or_default(); let mut g = M.lock().unwrap(); let m = g.get_or_insert_default(); if m.len() > 600 { m.clear(); } m.insert(pid, (p.clone(), Instant::now())); p
}
/// which process has a local port open: (tcp, port) → process
pub fn owners() -> HashMap<(bool, u16), u32> { snapshot().into_iter().filter(|c| c.pid != 0).map(|c| ((c.tcp, c.lp), c.pid)).collect() }

#[derive(Clone, Default, Debug)]
pub struct Conn { pub tcp: bool, pub state: u8, pub la: String, pub lp: u16, pub ra: String, pub rp: u16, pub pid: u32, pub file: String, pub path: String, pub key: String, pub name: String, pub svc: String, pub own: bool, pub cc: String, pub count: usize }
/// For the window: without connections that are over and without what V2Link's own programs do among themselves; their connections to one address are
/// one entry with a count. Short-lived UDP ports (every program opens one to ask something) are only a list of numbers.
pub fn page() -> (Vec<Conn>, HashSet<u16>) {
    let mut l: Vec<Conn> = Vec::with_capacity(256); let mut own: HashMap<(u32, String, u16), usize> = HashMap::new(); let mut udp = HashSet::new();
    for c in snapshot() {
        if c.pid == 0 || c.tcp && ![LISTEN, ASKING, 4, OPEN].contains(&c.state) { continue; } let p = path(c.pid); let mine = is_own(&p); let listen = c.state == LISTEN; let ra = c.ra.map_or(String::new(), |a| a.to_string());
        if !c.tcp { if c.lp >= 49152 { if !mine { udp.insert(c.lp); } continue; } } else if mine && !listen { if c.ra.map_or(false, |a| a.is_loopback()) { continue; } let k = (c.pid, ra.clone(), c.rp); if let Some(i) = own.get(&k) { l[*i].count += 1; continue; } own.insert(k, l.len()); }
        let key = programs::key(c.pid, &p); let file = if p.is_empty() { format!("pid {}", c.pid) } else { file_name(&p).to_string() }; let svc = programs::services(c.pid).iter().map(|x| x.1.clone()).collect::<Vec<_>>().join(", "); let name = if !key.is_empty() { programs::name(&key) } else if !svc.is_empty() { svc.clone() } else { file.clone() };
        l.push(Conn { tcp: c.tcp, state: c.state, la: c.la.to_string(), lp: c.lp, cc: geoip::of(&ra), ra, rp: c.rp, pid: c.pid, key: if key.is_empty() { file.clone() } else { key }, file, path: p, name, svc, own: mine, count: 1 });
    }
    (l, udp)
}
/// ends the open connections of these programs (IPv4; Windows Firewall takes care of the rest). Needs administrator rights
pub fn close(paths: &HashSet<String>) -> usize {
    let mut n = 0; unsafe { let b = table(|p, n| GetExtendedTcpTable(p, n, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0)); if b.is_empty() { return 0; } let t = b.as_ptr() as *const MIB_TCPTABLE_OWNER_PID; for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { if r.dwState == 2 || !paths.contains(&path(r.dwOwningPid).to_lowercase()) { continue; } let mut row = MIB_TCPROW_LH { dwLocalAddr: r.dwLocalAddr, dwLocalPort: r.dwLocalPort, dwRemoteAddr: r.dwRemoteAddr, dwRemotePort: r.dwRemotePort, ..Default::default() }; row.Anonymous.dwState = 12; if SetTcpEntry(&row) == 0 { n += 1; } } } n
}
/// programs that have a connection to the internet, or to V2Link's own ports, which is the way there: process → key
pub fn online() -> HashMap<u32, String> { let mut m = HashMap::new(); for c in snapshot() { if c.pid <= 4 || m.contains_key(&c.pid) || !c.tcp || c.state == LISTEN || c.state == 11 { continue; } let Some(a) = c.ra else { continue }; let away = match a { IpAddr::V4(x) => if x.is_loopback() { traffic::own_port(c.rp) } else { !x.is_private() && !x.is_link_local() }, IpAddr::V6(x) => if x.is_loopback() { traffic::own_port(c.rp) } else { x.segments()[0] & 0xffc0 != 0xfe80 } }; if !away { continue; } let p = path(c.pid); if !p.is_empty() { m.insert(c.pid, programs::key(c.pid, &p)); } } m }
