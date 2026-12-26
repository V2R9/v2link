//! What programs asked the engine for: the names of sites, and the way each connection took. The list only exists while connected.
use super::programs::{self, is_own};
use super::sys::image;
use super::{core, geoip, names, netstat, traffic};
use crate::logic::common::{ip4, is_ip, now};
use crate::logic::text::file_name;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
#[derive(Clone, Default, Debug)] pub struct Asked { pub t: i64, pub udp: bool, pub lp: u16, pub host: String, pub port: u16, pub out: String, pub file: String, pub key: String, pub name: String, pub cc: String, pub site: String }
static AT: AtomicU64 = AtomicU64::new(0);
/// the engine starts a new list
pub fn afresh() { AT.store(0, Relaxed); }
/// "example.com:443", "//example.com:443", "[2001:db8::1]:443" or "http://example.com/page" → the site and its port
fn place(s: &str) -> Option<(String, u16)> { let s = match s.strip_prefix("http://") { Some(r) => { let r = r.split(['/', '?', '#']).next()?; if r.rfind(':').map_or(true, |c| r.rfind(']').map_or(false, |b| c < b)) { format!("{r}:80") } else { r.to_string() } } None => s.trim_start_matches('/').to_string() }; let (h, p) = s.rsplit_once(':')?; let h = h.trim_matches(['[', ']']).to_lowercase(); if h.is_empty() { None } else { Some((h, p.parse().ok()?)) } }
/// what is new since the last look. V2Link's own questions are left out, and those that only look for devices at home
pub fn read() -> Vec<Asked> {
    let p = core::access_log(); let Ok(mut f) = std::fs::OpenOptions::new().read(true).share_mode(7).open(&p) else { return vec![] }; let len = f.metadata().map_or(0, |m| m.len()); let mut from = AT.load(Relaxed); if len < from { from = 0; } let from = from.max(len.saturating_sub(512 * 1024)); if len == from { return vec![]; } let mut b = vec![]; if f.seek(SeekFrom::Start(from)).is_err() || f.read_to_end(&mut b).is_err() { return vec![]; } let Some(last) = b.iter().rposition(|c| *c == b'\n') else { return vec![] };
    let next = from + last as u64 + 1; if next > 1 << 20 { super::sys::empty(&p); AT.store(0, Relaxed); } else { AT.store(next, Relaxed); } let mut own = None; let mut out = vec![];
    for l in String::from_utf8_lossy(&b[..last]).lines() {
        // 2026/12/26 08:00:00.123 from tcp:127.0.0.1:50000 accepted tcp:example.com:443 [socks-in -> proxy]
        let w: Vec<&str> = l.split(' ').collect(); let Some(i) = w.iter().position(|x| *x == "accepted") else { continue }; if i < 2 || w.len() < i + 3 { continue; } let Some(lp) = w[i - 1].rsplit_once(':').and_then(|x| x.1.parse::<u16>().ok()) else { continue }; let (udp, to) = match w[i + 1].split_once(':') { Some(("tcp", r)) => (false, r), Some(("udp", r)) => (true, r), _ => (false, w[i + 1]) }; let Some((host, port)) = place(to) else { continue };
        let tail = w[i + 2..].join(" "); let Some(q) = tail.find('[').and_then(|a| Some(&tail[a + 1..a + tail[a..].find(']')?])) else { continue }; let v: Vec<&str> = q.split(' ').collect(); let (by, way) = if v.len() == 3 { (v[0], v[2]) } else { ("", v[v.len() - 1]) };
        if by.starts_with("probe") || way.ends_with("dns-out") || way == "api" || host.starts_with("ff0") || host == "255.255.255.255" || ip4(&host).map_or(false, |a| (224..240).contains(&(a >> 24))) { continue; }
        let m = own.get_or_insert_with(netstat::owners); let pid = m.get(&(!udp, lp)).copied().unwrap_or_else(|| traffic::pid_of(udp, lp)); let path = if pid > 4 { image(pid).unwrap_or_default() } else { String::new() }; if is_own(&path) { continue; } let key = programs::key(pid, &path); let ip = is_ip(&host);
        out.push(Asked { t: now(), udp, lp, port, out: way.into(), file: file_name(&path).into(), name: if path.is_empty() { String::new() } else { programs::name(&key) }, key, cc: if ip { geoip::of(&host) } else { String::new() }, site: if ip { names::later(&host) } else { String::new() }, host });
    }
    out
}
