//! LAN Party's side towards people: who this PC is, chat, files, and what friends are playing.
use super::meet::readable;
use super::mesh::{self, Opt, Peer};
use super::sys::{go, is_admin, log, paths, wide, write_atomic};
use super::tls::random;
use super::{seal, setup};
use crate::logic::common::{ip4, now};
use crate::logic::json::*;
use crate::logic::parser::Res;
use crate::logic::text::{b64bytes, b64encode};
use crate::pages::lan as page;
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn id_file() -> PathBuf { paths().data.join("lan-id.json") }
fn chat_file() -> PathBuf { paths().data.join("lan-chat.json") }
/// for tests: no network card, and files go over this PC's own loop
static ALONE: AtomicBool = AtomicBool::new(false);
pub fn alone() { ALONE.store(true, Relaxed); }

// ---------- on, off, settings ----------
/// the permanent key stays on this PC, locked to this Windows account
fn identity() -> Res<(seal::Pair, Option<u32>)> {
    if let Ok(t) = std::fs::read_to_string(id_file()) { let j: Value = serde_json::from_str(t.trim_start_matches('\u{feff}')).unwrap_or(Value::Null); match b64bytes(j.s("key")).and_then(|b| seal::unprotect(&b)).ok_or("the key can’t be read".to_string()).and_then(|k| seal::Pair::import(&k)) { Ok(p) => return Ok((p, ip4(j.s("ip")))), Err(e) => log(format!("[LAN] {e}")) } }
    let p = seal::Pair::new()?; keep(&p.export()?, None); Ok((p, None))
}
fn keep(key: &[u8], ip: Option<u32>) { if let Some(k) = seal::protect(key) { let _ = write_atomic(&id_file(), &json!({ "key": b64encode(&k), "ip": ip.map(mesh::text) }).to_string()); } }
pub fn save_ip(ip: u32) { if let Ok(t) = std::fs::read_to_string(id_file()) { if let Ok(mut j) = serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')) { j.put("ip", mesh::text(ip)); let _ = write_atomic(&id_file(), &j.to_string()); } } }
/// (worker) the settings as they are now: turns it on, off, or changes it. name: used when no other was chosen
pub fn set(m: &Value, name: &str, socks: i64, http: i64) -> Res<()> {
    static ONE: Mutex<()> = Mutex::new(()); let _g = ONE.lock().unwrap(); mesh::vpn_ports(socks, http); let nets: Vec<(String, String, String)> = m.a("nets").iter().filter(|n| n.at("on") != &Value::Bool(false) && !n.s("name").trim().is_empty()).map(|n| (n.s("id").into(), n.s("name").into(), n.s("pass").into())).collect();
    if !m.b("on") || nets.is_empty() { stop(); return Ok(()); } let nick: String = first(&[m.s("nick").trim(), name, "Player"]).chars().take(24).collect(); let or = |k: &str, d: bool| m.at(k).as_bool().unwrap_or(d);
    let o = Opt { nick, port: m.i("port") as u16, mtu: if m.i("mtu") > 0 { m.i("mtu") as u32 } else { 1300 }, path: first(&[m.s("path"), "auto"]), relay: or("relay", true), upnp: or("upnp", true), files: m.b("files"), rdp: m.b("rdp"), priority: or("priority", true), presence: or("presence", true), servers: strings(m.a("servers")), blocked: strings(m.a("blocked")).into_iter().collect::<HashSet<_>>(), card: !ALONE.load(Relaxed) };
    if mesh::running() { mesh::apply(o); } else { let (k, ip) = identity()?; mesh::start(k, ip, o); mesh::playing(&GAME.lock().unwrap()); log(format!("LAN on ({} networks)", nets.len())); } mesh::set_nets(nets); Ok(())
}
pub fn stop() { if !mesh::running() { return; } mesh::stop(); for t in FILES.lock().unwrap().iter() { t.end(); } log("LAN off"); }
static GAME: Mutex<String> = Mutex::new(String::new());
pub fn playing(name: &str) { *GAME.lock().unwrap() = name.into(); mesh::playing(name); }

// ---------- chat ----------
#[derive(Clone, Default, Debug)] pub struct Said { pub net: String, pub me: bool, pub from: String, pub nick: String, pub text: String, pub at: i64, pub to: String, pub to_nick: String, pub n: i64 }
static CHAT: Mutex<Option<Value>> = Mutex::new(None);
fn chats<T>(f: impl FnOnce(&mut Value) -> T) -> T { let mut g = CHAT.lock().unwrap(); f(g.get_or_insert_with(|| std::fs::read_to_string(chat_file()).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok()).filter(|v| v.is_object()).unwrap_or(json!({})))) }
fn said(v: &Value) -> Said { Said { net: v.s("net").into(), me: v.b("me"), from: v.s("from").into(), nick: v.s("nick").into(), text: v.s("text").into(), at: v.i("at"), to: v.s("to").into(), to_nick: v.s("toNick").into(), n: v.num("n").unwrap_or(-1.0) as i64 } }
fn note_down(net: &str, v: Value) { let s = said(&v); chats(|c| { let m = c.as_object_mut().unwrap(); let l = m.entry(net).or_insert(json!([])); if !l.is_array() { *l = json!([]); } let l = l.as_array_mut().unwrap(); l.push(v); let n = l.len(); if n > 300 { l.drain(..n - 300); } let _ = write_atomic(&chat_file(), &c.to_string()); }); page::chat(s); }
pub fn log_of(net: &str) -> Vec<Said> { chats(|c| c.get(net).and_then(|l| l.as_array()).map_or(vec![], |l| l.iter().map(said).collect())) }
/// what isn’t shown needs no memory
pub fn forget() { *CHAT.lock().unwrap() = None; }
pub fn clear(net: &str) { chats(|c| { c.as_object_mut().unwrap().shift_remove(net); let _ = write_atomic(&chat_file(), &c.to_string()); }); }
/// to: "" = everybody
pub fn write(net: &str, to: &str, text: &str) {
    let t: String = text.trim().chars().take(4000).collect(); if t.is_empty() { return; } let n = mesh::tell(net, to, &json!({ "k": "chat", "t": t, "p": !to.is_empty() })); let Some((nick, _)) = mesh::me() else { return }; let who = if to.is_empty() { None } else { mesh::peer(net, to).map(|p| p.nick) };
    note_down(net, json!({ "net": net, "me": true, "nick": nick, "text": t, "at": now(), "to": if to.is_empty() { Value::Null } else { to.into() }, "toNick": who, "n": n }));
}
/// (any thread) a member sent something
pub fn message(p: Peer, j: Value) {
    match j.s("k") {
        "chat" => { let t = j.s("t"); if t.is_empty() || t.chars().count() > 4000 { return; } note_down(&p.net, json!({ "net": p.net, "me": false, "from": p.id, "nick": p.nick, "text": t, "at": now(), "to": if j.b("p") { json!("me") } else { Value::Null } })); }
        "file" => { let id = clean(j.s("id")); let (size, port) = (j.i("size"), j.i("port")); if id.is_empty() || size < 0 || !(1..65536).contains(&port) { return; } let t = Arc::new(Transfer { id, net: p.net, peer: p.id, nick: p.nick, name: safe(j.s("name")), size: size as u64, token: j.s("token").into(), incoming: true, ip: p.ip, port: port as u16, at: now(), st: Mutex::new(St { state: "offer", ..Default::default() }), sock: Mutex::new(None) }); { let mut l = FILES.lock().unwrap(); if l.len() > 40 || l.iter().any(|x| x.id == t.id) { return; } l.insert(0, t.clone()); } t.tell(); }
        "fileNo" => { let id = clean(j.s("id")); if let Some(t) = file(&id).filter(|t| t.peer == p.id) { t.set(if t.incoming { "cancelled" } else { "declined" }); t.end(); t.tell(); } }
        _ => {}
    }
}
fn clean(s: &str) -> String { s.chars().filter(|c| c.is_alphanumeric()).take(40).collect() }
fn safe(n: &str) -> String { let n = n.replace('/', "\\"); let n: String = n.rsplit('\\').next().unwrap_or("").chars().map(|c| if c < ' ' || "<>:\"|?*".contains(c) { '_' } else { c }).collect(); let n = n.trim().trim_end_matches('.').to_string(); if n.is_empty() { return "file".into(); } if n.chars().count() <= 150 { return n; } let ext = n.rsplit_once('.').map_or(String::new(), |x| format!(".{}", x.1.chars().take(20).collect::<String>())); n.chars().take(100).collect::<String>() + &ext }

// ---------- files: straight from PC to PC over the private network ----------
#[derive(Default, Clone)] struct St { state: &'static str, done: u64, speed: f64, path: String, error: String, told: Option<Instant> }
pub struct Transfer { id: String, net: String, peer: String, nick: String, name: String, size: u64, token: String, incoming: bool, ip: u32, port: u16, at: i64, st: Mutex<St>, sock: Mutex<Option<TcpStream>> }
/// how a file is doing
#[derive(Clone, Default)] pub struct Show { pub id: String, pub net: String, pub nick: String, pub name: String, pub size: u64, pub done: u64, pub speed: f64, /** offer, waiting, moving, done, failed, declined, cancelled, expired */ pub state: &'static str, pub incoming: bool, pub path: String, pub error: String, pub at: i64 }
static FILES: Mutex<Vec<Arc<Transfer>>> = Mutex::new(vec![]);
fn file(id: &str) -> Option<Arc<Transfer>> { FILES.lock().unwrap().iter().find(|t| t.id == id).cloned() }
pub fn transfers() -> Vec<Show> { FILES.lock().unwrap().iter().map(|t| t.show()).collect() }
impl Transfer {
    fn show(&self) -> Show { let s = self.st.lock().unwrap(); Show { id: self.id.clone(), net: self.net.clone(), nick: self.nick.clone(), name: self.name.clone(), size: self.size, done: s.done, speed: s.speed, state: s.state, incoming: self.incoming, path: s.path.clone(), error: s.error.clone(), at: self.at } }
    fn state(&self) -> &'static str { self.st.lock().unwrap().state }
    fn set(&self, s: &'static str) { self.st.lock().unwrap().state = s; }
    fn tell(&self) { page::file(self.show()); }
    fn end(&self) { if let Some(s) = self.sock.lock().unwrap().take() { let _ = s.shutdown(Shutdown::Both); } let mut s = self.st.lock().unwrap(); if matches!(s.state, "offer" | "waiting" | "moving") { s.state = "cancelled"; } }
    fn over(&self, r: Res<()>) { let mut s = self.st.lock().unwrap(); if !matches!(s.state, "declined" | "cancelled" | "expired") { match r { Ok(()) => s.state = "done", Err(e) => { s.state = "failed"; s.error = e; } } } drop(s); self.end(); self.tell(); }
    fn pump(&self, mut from: impl Read, mut to: impl Write) -> Res<()> {
        let mut b = vec![0u8; 1 << 16]; let (t, mut mark, mut at) = (Instant::now(), 0u64, 0.0f64); let mut done = 0u64; let e = |x: std::io::Error| x.to_string();
        while done < self.size { let n = from.read(&mut b[..(self.size - done).min(1 << 16) as usize]).map_err(e)?; if n == 0 { break; } to.write_all(&b[..n]).map_err(e)?; done += n as u64; let s = t.elapsed().as_secs_f64(); let mut g = self.st.lock().unwrap(); g.done = done; if s - at > 0.5 { let v = (done - mark) as f64 / (s - at); g.speed = if g.speed == 0.0 { v } else { g.speed * 0.6 + v * 0.4 }; mark = done; at = s; } if g.told.map_or(true, |x| x.elapsed().as_millis() > 200) { g.told = Some(Instant::now()); drop(g); self.tell(); } } Ok(())
    }
    fn serve(&self, l: TcpListener) -> Res<()> {
        let t = Instant::now(); while !readable(&l, 1000) { if self.state() != "waiting" { return Ok(()); } if t.elapsed().as_secs() > 900 { self.set("expired"); return Ok(()); } } let e = |x: std::io::Error| x.to_string(); let (mut s, _) = l.accept().map_err(e)?; drop(l); let _ = s.set_nodelay(true); let _ = s.set_read_timeout(Some(Duration::from_secs(30))); let _ = s.set_write_timeout(Some(Duration::from_secs(60))); *self.sock.lock().unwrap() = s.try_clone().ok();
        let mut k = [0u8; 32]; if s.read_exact(&mut k).is_err() || k != self.token.as_bytes() { return Err("Someone else tried to take the file.".into()); } self.set("moving"); let p = self.st.lock().unwrap().path.clone(); let f = File::open(&p).map_err(e)?; self.pump(f, &s)?; let _ = s.shutdown(Shutdown::Write); let _ = s.read(&mut k[..1]); Ok(()) // until the other side says "got everything"
    }
    fn fetch(&self) -> Res<()> {
        let e = |x: std::io::Error| x.to_string(); let test = ALONE.load(Relaxed); let dir = if test { paths().data.join("received") } else { setup::folder(&windows::Win32::UI::Shell::FOLDERID_Downloads).ok_or("The Downloads folder was not found.")?.join("V2Link") }; std::fs::create_dir_all(&dir).map_err(e)?; if self.size + 50_000_000 > free(&dir) { return Err("There is not enough free space on the disk.".into()); }
        let (stem, ext) = match self.name.rsplit_once('.') { Some((a, b)) if !a.is_empty() => (a.to_string(), format!(".{b}")), _ => (self.name.clone(), String::new()) }; let part = |p: &PathBuf| { let mut o = p.as_os_str().to_owned(); o.push(".part"); PathBuf::from(o) }; let mut p = dir.join(&self.name); let mut i = 2; while p.exists() || part(&p).exists() { p = dir.join(format!("{stem} ({i}){ext}")); i += 1; } let tmp = part(&p);
        let r = (|| { let to = SocketAddr::from((if test { Ipv4Addr::LOCALHOST } else { self.ip.into() }, self.port)); let mut s = TcpStream::connect_timeout(&to, Duration::from_secs(12)).map_err(|_| "The other PC did not answer.")?; let _ = s.set_nodelay(true); let _ = s.set_read_timeout(Some(Duration::from_secs(60))); *self.sock.lock().unwrap() = s.try_clone().ok(); s.write_all(self.token.as_bytes()).map_err(e)?; let f = File::create_new(&tmp).map_err(e)?; self.pump(&s, f)?; if self.st.lock().unwrap().done != self.size { return Err("The connection was lost before the end of the file.".to_string()); } let _ = s.write_all(&[1]); std::fs::rename(&tmp, &p).map_err(e) })();
        if r.is_err() { let _ = std::fs::remove_file(&tmp); } else { self.st.lock().unwrap().path = p.to_string_lossy().into_owned(); } r
    }
}
fn free(d: &std::path::Path) -> u64 { let w = wide(&d.to_string_lossy()); let mut n = 0u64; unsafe { let _ = windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(windows::core::PCWSTR(w.as_ptr()), Some(&mut n), None, None); } n }
pub fn offer(net: &str, to: &str, path: &str) -> Res<()> {
    let (_, ip) = mesh::me().ok_or("Turn the network on first.")?; let p = mesh::peer(net, to).filter(|p| p.online).ok_or("This friend is offline.")?; let test = ALONE.load(Relaxed); if !test && !mesh::has_card() { return Err(if is_admin() { "Sending files needs the network card, and it did not start." } else { "Sending files needs the network card: restart V2Link as administrator." }.into()); }
    let m = std::fs::metadata(path).map_err(|_| "The file does not exist.")?; let l = TcpListener::bind((if test { Ipv4Addr::LOCALHOST } else { ip.into() }, 0)).map_err(|e| e.to_string())?; let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let t = Arc::new(Transfer { id: super::tls::hex(&random::<16>()), net: net.into(), peer: to.into(), nick: p.nick, name: crate::logic::text::file_name(path).into(), size: m.len(), token: b64encode(&random::<24>()), incoming: false, ip: p.ip, port, at: now(), st: Mutex::new(St { state: "waiting", path: path.into(), ..Default::default() }), sock: Mutex::new(None) });
    FILES.lock().unwrap().insert(0, t.clone()); mesh::tell(net, to, &json!({ "k": "file", "id": t.id, "name": t.name, "size": t.size, "port": port, "token": t.token })); t.tell(); go(move || { let r = t.serve(l); t.over(r); }); Ok(())
}
pub fn answer(id: &str, yes: bool) {
    let Some(t) = file(id) else { return }; if !yes || !t.incoming || t.state() != "offer" { mesh::tell(&t.net, &t.peer, &json!({ "k": "fileNo", "id": id })); t.set("cancelled"); t.end(); t.tell(); return; } t.set("moving"); t.tell(); go(move || { let r = t.fetch(); t.over(r); });
}
