//! A connection to one meeting server (MQTT). Members of a network leave each other short encrypted notes there ("this is where you can reach
//! me"). The server sees a random-looking room name and unreadable notes, nothing else. Only the first contact uses it.
use super::mesh;
use super::sys::{go, nap};
use super::tls::{dial, hex, random, Tls};
use crate::logic::common::rnd;
use crate::logic::parser::Res;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::windows::io::AsRawSocket;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::Win32::Networking::WinSock::*;

/// until there is something to read (or it was closed); false: this time went by
pub fn readable(s: &impl AsRawSocket, ms: i32) -> bool { let mut f = [WSAPOLLFD { fd: SOCKET(s.as_raw_socket() as usize), events: POLLRDNORM, revents: WSAPOLL_EVENT_FLAGS(0) }]; unsafe { WSAPoll(f.as_mut_ptr(), 1, ms.max(0)) != 0 } }

enum Way { Plain(TcpStream), Safe(Tls) }
impl Way { fn get(&mut self, b: &mut [u8]) -> std::io::Result<usize> { match self { Way::Plain(s) => s.read(b), Way::Safe(s) => s.read(b) } } fn put(&mut self, d: &[u8]) -> std::io::Result<()> { match self { Way::Plain(s) => s.write_all(d), Way::Safe(s) => s.write_all(d) } } fn more(&self) -> bool { match self { Way::Plain(_) => false, Way::Safe(s) => s.ready() } } }
pub struct Meeting { pub host: String, port: u16, tls: bool, way: Mutex<Option<Way>>, raw: Mutex<Option<TcpStream>>, on: AtomicBool, over: AtomicBool, said: Mutex<(&'static str, String)> }
impl Meeting {
    pub fn new(addr: &str) -> Option<Arc<Meeting>> {
        let (tls, rest) = match addr.split_once("://") { Some((s, r)) => (s != "mqtt" && s != "tcp", r), None => (true, addr) }; let rest = rest.trim_end_matches('/'); let (h, p) = match rest.rsplit_once(':') { Some((h, p)) => (h, p.parse().ok()?), None => (rest, if tls { 8883 } else { 1883 }) }; if h.is_empty() { return None; }
        Some(Arc::new(Meeting { host: h.into(), port: p, tls, way: Mutex::new(None), raw: Mutex::new(None), on: AtomicBool::new(false), over: AtomicBool::new(false), said: Mutex::new(("", String::new())) }))
    }
    pub fn start(self: &Arc<Self>) { let m = self.clone(); go(move || m.run()); }
    pub fn connected(&self) -> bool { self.on.load(Relaxed) }
    /// how it is reached, and what went wrong last
    pub fn said(&self) -> (&'static str, String) { self.said.lock().unwrap().clone() }
    pub fn stop(&self) { self.over.store(true, Relaxed); self.on.store(false, Relaxed); if let Some(s) = self.raw.lock().unwrap().take() { let _ = s.shutdown(Shutdown::Both); } }
    fn run(&self) {
        let mut wait = 2u64;
        while !self.over.load(Relaxed) {
            for vpn in [false, true] {
                let px = if vpn { mesh::vpn_http() } else { 0 }; if vpn && px <= 0 { continue; }
                let r = self.open(px).and_then(|_| { wait = 2; *self.said.lock().unwrap() = (if px > 0 { "vpn" } else { "direct" }, String::new()); self.on.store(true, Relaxed); for r in mesh::rooms() { self.subscribe(&r); } mesh::met(); self.listen() });
                if let Err(e) = r { self.said.lock().unwrap().1 = e; } let was = self.on.swap(false, Relaxed); *self.way.lock().unwrap() = None; *self.raw.lock().unwrap() = None; if was || self.over.load(Relaxed) { break; }
            }
            let t = Instant::now(); let ms = wait * 1000 + rnd() % 2000; while !self.over.load(Relaxed) && (t.elapsed().as_millis() as u64) < ms { nap(500); } wait = (wait * 2).min(60);
        }
    }
    fn open(&self, proxy: i64) -> Res<()> {
        let e = |x: std::io::Error| x.to_string(); let mut s = if proxy > 0 { dial("127.0.0.1", proxy as u16, 10_000)? } else { dial(&self.host, self.port, 8000)? };
        if proxy > 0 { s.write_all(format!("CONNECT {0}:{1} HTTP/1.1\r\nHost: {0}:{1}\r\n\r\n", self.host, self.port).as_bytes()).map_err(e)?; let mut h = vec![]; let mut one = [0u8; 1]; while !h.ends_with(b"\r\n\r\n") && h.len() < 4096 { if s.read(&mut one).map_err(e)? == 0 { return Err("closed".into()); } h.push(one[0]); } if String::from_utf8_lossy(&h).split(' ').nth(1) != Some("200") { return Err("the VPN could not reach the meeting server".into()); } }
        *self.raw.lock().unwrap() = Some(s.try_clone().map_err(e)?); if self.over.load(Relaxed) { return Err("Stopped".into()); } let mut w = if self.tls { Way::Safe(Tls::new(s, &self.host, true, true).map_err(e)?) } else { Way::Plain(s) };
        let mut b = vec![0, 4, b'M', b'Q', b'T', b'T', 4, 2, 0, 60]; text(&mut b, &format!("v2l{}", hex(&random::<8>()))); w.put(&packet(0x10, &b)).map_err(e)?; let mut h = [0u8; 4]; let mut n = 0; while n < 4 { let k = w.get(&mut h[n..]).map_err(e)?; if k == 0 { break; } n += k; } if n < 4 || h[0] != 0x20 || h[3] != 0 { return Err("the meeting server refused".into()); } *self.way.lock().unwrap() = Some(w); Ok(())
    }
    /// until it ends
    fn listen(&self) -> Res<()> {
        let raw = self.raw.lock().unwrap().as_ref().and_then(|s| s.try_clone().ok()).ok_or("Stopped")?; let mut b: Vec<u8> = vec![]; let mut part = [0u8; 4096]; let (mut heard, mut beat) = (Instant::now(), Instant::now());
        loop {
            let more = self.way.lock().unwrap().as_ref().map_or(false, |w| w.more()); let got = more || readable(&raw, 40_000 - beat.elapsed().as_millis().min(40_000) as i32); if self.over.load(Relaxed) { return Ok(()); }
            if beat.elapsed().as_secs() >= 40 { beat = Instant::now(); self.put(&packet(0xC0, &[]))?; } if heard.elapsed().as_secs() > 100 { return Err("no answer".into()); } if !got { continue; }
            let n = match self.way.lock().unwrap().as_mut().ok_or("Stopped")?.get(&mut part) { Ok(0) => return Err("the meeting server closed the connection".into()), Ok(n) => n, Err(x) if matches!(x.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue, Err(x) => return Err(x.to_string()) }; heard = Instant::now(); b.extend_from_slice(&part[..n]);
            loop {
                let (mut len, mut i) = (0usize, 1); let whole = loop { if i > 4 { return Err("oversized packet".into()); } let Some(c) = b.get(i) else { break false }; len |= (*c as usize & 127) << (7 * (i - 1)); i += 1; if c & 128 == 0 { break true; } }; if len > 256 * 1024 { return Err("oversized packet".into()); } if !whole || b.len() < i + len { break; }
                if b[0] & 0xF0 == 0x30 && len >= 2 { let d = &b[i..i + len]; let n = (d[0] as usize) << 8 | d[1] as usize; let at = 2 + n + if b[0] & 6 != 0 { 2 } else { 0 }; if at <= d.len() { mesh::note(&String::from_utf8_lossy(&d[2..2 + n]), &d[at..]); } } b.drain(..i + len);
            }
        }
    }
    fn put(&self, d: &[u8]) -> Res<()> { match self.way.lock().unwrap().as_mut() { Some(w) => w.put(d).map_err(|e| e.to_string()), None => Err("Stopped".into()) } }
    pub fn subscribe(&self, room: &str) { let mut b = vec![0, 1]; text(&mut b, room); b.push(0); let _ = self.put(&packet(0x82, &b)); }
    pub fn publish(&self, room: &str, note: &[u8]) { let mut b = vec![]; text(&mut b, room); b.extend_from_slice(note); let _ = self.put(&packet(0x30, &b)); }
}
fn text(b: &mut Vec<u8>, s: &str) { b.extend((s.len() as u16).to_be_bytes()); b.extend_from_slice(s.as_bytes()); }
fn packet(kind: u8, d: &[u8]) -> Vec<u8> { let mut b = vec![kind]; let mut n = d.len(); loop { let c = (n % 128) as u8; n /= 128; b.push(if n > 0 { c | 128 } else { c }); if n == 0 { break; } } b.extend_from_slice(d); b }
