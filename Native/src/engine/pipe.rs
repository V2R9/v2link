//! One connection to a test server on the internet, kept open from one request to the next, so a ping measures the way and not the
//! handshake. Through a SOCKS port it is plain HTTP on purpose: with fifty servers at once the encryption of every single request would
//! measure this PC. (The way to the VPN server is encrypted as always, and what travels is random test data.)
use super::tls::Tls;
use crate::logic::parser::Res;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::os::windows::io::AsRawSocket;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinSock::{setsockopt, LINGER, SOCKET, SOL_SOCKET, SO_LINGER};

pub const MAIN: &str = "speed.cloudflare.com";
/// for downloads when the first says "too many requests"
const SPARE: &str = "cachefly.cachefly.net";
pub fn noise() -> &'static [u8] { static N: OnceLock<Vec<u8>> = OnceLock::new(); N.get_or_init(|| { let mut x = crate::logic::common::rnd() | 1; let mut v = Vec::with_capacity(1 << 20); while v.len() < 1 << 20 { x ^= x << 13; x ^= x >> 7; x ^= x << 17; v.extend(x.to_le_bytes()); } v }) }

/// a test that is running: everything it has open can be cut off at once
#[derive(Default)] pub struct Run { stop: AtomicBool, late: AtomicBool, open: Mutex<HashMap<u64, (TcpStream, bool)>> }
static ID: AtomicU64 = AtomicU64::new(1);
impl Run {
    pub fn over(&self) -> bool { self.stop.load(Relaxed) }
    pub fn stop(&self) { self.stop.store(true, Relaxed); for (s, _) in self.open.lock().unwrap().values() { let _ = s.shutdown(Shutdown::Both); } }
    /// those that are still opening don’t get any more time
    pub fn cut(&self) { self.late.store(true, Relaxed); for (s, new) in self.open.lock().unwrap().values() { if *new { let _ = s.shutdown(Shutdown::Both); } } }
    pub fn go_on(&self) { self.late.store(false, Relaxed); }
}
enum Io { Plain(TcpStream), Safe(Box<Tls>) }
/// how to get there
#[derive(Clone, Copy, Debug)] pub enum Way { Socks(u16), /** 0: no proxy */ Http(u16) }
pub struct Pipe { io: Io, raw: TcpStream, b: Vec<u8>, at: usize, end: usize, left: i64, host: &'static str, way: Way, pub closed: bool, id: u64, run: Arc<Run> }
impl Drop for Pipe { fn drop(&mut self) { let l = LINGER { l_onoff: 1, l_linger: 0 }; unsafe { let _ = setsockopt(SOCKET(self.raw.as_raw_socket() as usize), SOL_SOCKET, SO_LINGER, Some(std::slice::from_raw_parts(&l as *const _ as *const u8, size_of::<LINGER>()))); } self.run.open.lock().unwrap().remove(&self.id); } } // at once: nothing that is still queued matters any more
fn left(until: Instant) -> Res<Duration> { let d = until.saturating_duration_since(Instant::now()); if d.is_zero() { Err("Timed out".into()) } else { Ok(d) } }
fn why(e: std::io::Error) -> String { match e.kind() { std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => "Timed out".into(), _ => "The connection was closed".into() } }

impl Pipe {
    pub fn open(run: &Arc<Run>, way: Way, ms: u64) -> Res<Pipe> { Pipe::to(run, way, MAIN, Instant::now() + Duration::from_millis(ms)) }
    fn to(run: &Arc<Run>, way: Way, host: &'static str, until: Instant) -> Res<Pipe> {
        if run.over() || run.late.load(Relaxed) { return Err("Stopped".into()); } let port = match way { Way::Socks(p) | Way::Http(p) => p }; let s = if port > 0 { TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), left(until)?).map_err(|_| "The test port refused")? } else { super::tls::dial(host, 443, left(until)?.as_millis() as u64)? }; let _ = s.set_nodelay(true);
        let id = ID.fetch_add(1, Relaxed); let raw = s.try_clone().map_err(why)?; run.open.lock().unwrap().insert(id, (s.try_clone().map_err(why)?, true)); let mut p = Pipe { io: Io::Plain(s), raw, b: vec![0; 16384], at: 0, end: 0, left: 0, host, way, closed: false, id, run: run.clone() };
        match way {
            Way::Socks(_) => { p.send(&[5, 1, 0], until)?; p.need(2, until)?; if p.b[p.at + 1] != 0 { return Err("The test port refused".into()); } p.at += 2; let mut q = vec![5, 1, 0, 3, host.len() as u8]; q.extend(host.as_bytes()); q.extend([0, 80]); p.send(&q, until)?; p.need(10, until)?; if p.b[p.at + 1] != 0 { return Err("The server refused".into()); } p.at += 10; }
            Way::Http(port) => { if port > 0 { p.send(format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n").as_bytes(), until)?; if p.head(until)? != 200 { return Err("The server refused".into()); } p.at = 0; p.end = 0; } let s = p.raw.try_clone().map_err(why)?; let _ = s.set_read_timeout(Some(left(until)?)); p.io = Io::Safe(Box::new(Tls::new(s, host, true, true).map_err(|e| e.to_string())?)); }
        } Ok(p)
    }
    fn send(&mut self, d: &[u8], until: Instant) -> Res<()> { let _ = self.raw.set_write_timeout(Some(left(until)?)); let r = match &mut self.io { Io::Plain(s) => s.write_all(d), Io::Safe(s) => s.write_all(d) }; r.map_err(|e| { self.closed = true; why(e) }) }
    fn read(&mut self, until: Instant) -> Res<usize> { let t = match left(until) { Ok(t) => t, Err(e) => { self.closed = true; return Err(e); } }; let _ = self.raw.set_read_timeout(Some(t)); let b = &mut self.b[self.end..]; let r = match &mut self.io { Io::Plain(s) => s.read(b), Io::Safe(s) => s.read(b) }; match r { Ok(n) if n > 0 => { self.end += n; Ok(n) } Ok(_) => { self.closed = true; Err("The connection was closed".into()) } Err(e) => { self.closed = true; Err(why(e)) } } }
    fn need(&mut self, n: usize, until: Instant) -> Res<()> { while self.end - self.at < n { if self.at == self.end { self.at = 0; self.end = 0; } if self.end == self.b.len() { self.b.copy_within(self.at..self.end, 0); self.end -= self.at; self.at = 0; if self.end == self.b.len() { return Err("Unexpected answer".into()); } } self.read(until)?; } Ok(()) }
    /// reads the head of an answer and gives its status; what follows is `left` bytes long (-1: in chunks)
    fn head(&mut self, until: Instant) -> Res<u16> {
        loop {
            if let Some(i) = self.b[self.at..self.end].windows(4).position(|w| w == b"\r\n\r\n") { let t = String::from_utf8_lossy(&self.b[self.at..self.at + i]).into_owned(); self.at += i + 4; self.left = 0; for l in t.lines().skip(1) { let Some((k, v)) = l.split_once(':') else { continue }; if k.eq_ignore_ascii_case("content-length") { self.left = v.trim().parse().unwrap_or(0); } else if k.eq_ignore_ascii_case("transfer-encoding") && v.to_lowercase().contains("chunked") { self.left = -1; break; } } return Ok(t.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0)); }
            let n = self.end - self.at + 1; self.need(n, until)?;
        }
    }
    /// the rest of a short answer, so the connection is ready for the next request
    fn rest(&mut self, until: Instant) -> Res<()> {
        if self.left >= 0 { while self.left > 0 { if self.at == self.end { self.need(1, until)?; } let n = (self.end - self.at).min(self.left as usize); self.at += n; self.left -= n as i64; } return Ok(()); }
        loop { let i = loop { if let Some(i) = self.b[self.at..self.end].iter().position(|c| *c == b'\n') { break i; } let n = self.end - self.at + 1; self.need(n, until)?; }; let l = String::from_utf8_lossy(&self.b[self.at..self.at + i]).trim().to_string(); self.at += i + 1; let mut n = usize::from_str_radix(l.split(';').next().unwrap().trim(), 16).map_err(|_| "Unexpected answer")? + 2; let last = n == 2; while n > 0 { if self.at == self.end { self.need(1, until)?; } let k = n.min(self.end - self.at); self.at += k; n -= k; } if last { return Ok(()); } }
    }
    fn ask(&mut self, line: &str, more: &str, until: Instant) -> Res<()> { let q = format!("{line} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64)\r\nAccept: */*\r\n{more}\r\n", self.host); self.send(q.as_bytes(), until) }
    /// it is open now: a later "no more time" isn’t meant for it
    fn known(&self) { if let Some(x) = self.run.open.lock().unwrap().get_mut(&self.id) { x.1 = false; } }
    /// one small question and its answer, in ms
    pub fn ping(&mut self, ms: u64) -> Res<f64> { let until = Instant::now() + Duration::from_millis(ms); let t = Instant::now(); self.ask("GET /__down?bytes=0", "", until)?; self.head(until)?; self.rest(until)?; self.known(); Ok(t.elapsed().as_secs_f64() * 1000.0) }
    /// opens one and asks once: (the pipe, how long that took)
    pub fn hello(run: &Arc<Run>, way: Way, ms: u64) -> Res<(Pipe, f64)> { let t = Instant::now(); let mut p = Pipe::open(run, way, ms)?; let left = ms.saturating_sub(t.elapsed().as_millis() as u64).max(1); p.ping(left)?; Ok((p, t.elapsed().as_secs_f64() * 1000.0)) }
    /// sends this many bytes; done when the test server has said that all of them arrived
    pub fn post(&mut self, size: usize, ms: u64) -> Res<()> { let until = Instant::now() + Duration::from_millis(ms); self.ask("POST /__up", &format!("Content-Type: application/octet-stream\r\nContent-Length: {size}\r\n"), until)?; let n = noise(); let mut sent = 0; while sent < size { let k = (size - sent).min(65536); let from = sent % (n.len() - 65536); self.send(&n[from..from + k], until)?; sent += k; } let s = self.head(until)?; self.rest(until)?; match s { 200 => Ok(()), 429 => Err("The test server is busy".into()), s => Err(format!("Status {s}")) } }
    /// receives until time is up; got hears of every piece
    pub fn get(&mut self, ms: u64, got: &mut dyn FnMut(usize)) -> Res<()> {
        let until = Instant::now() + Duration::from_millis(ms);
        loop {
            self.ask(if self.host == MAIN { "GET /__down?bytes=50000000" } else { "GET /50mb.test" }, "", until)?; let s = self.head(until)?;
            if s != 200 { if self.host != MAIN { return Err(format!("Status {s}")); } let mut p = Pipe::to(&self.run, self.way, SPARE, until)?; p.known(); self.closed = true; return p.get(left(until)?.as_millis() as u64, got); }
            if self.end > self.at { let n = (self.end - self.at).min(self.left.max(0) as usize); got(n); self.left -= n as i64; } self.at = 0; self.end = 0;
            while self.left > 0 { self.end = 0; match self.read(until) { Ok(n) => { got(n); self.left -= n as i64; } Err(_) if self.run.over() || Instant::now() >= until => return Ok(()), Err(e) => return Err(e) } } self.at = 0; self.end = 0;
        }
    }
}
