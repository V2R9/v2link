//! Many connections on one thread. Windows says what is done (an I/O completion port), and small tasks go on from there. A connection
//! that waits costs a few hundred bytes: no thread, no buffer.
use super::sys::go;
use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::ffi::c_void;
use std::future::{poll_fn, Future};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::{pin, Pin};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};
use windows::core::PSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Networking::WinSock::*;
use windows::Win32::Storage::FileSystem::SetFileCompletionNotificationModes;
use windows::Win32::System::IO::*;

struct Shared { port: isize, ready: Mutex<VecDeque<u64>>, calls: Mutex<Vec<Box<dyn FnOnce() + Send>>>, thread: AtomicU64 }
impl Shared { fn h(&self) -> HANDLE { HANDLE(self.port as *mut c_void) } fn poke(&self) { unsafe { let _ = PostQueuedCompletionStatus(self.h(), 0, 0, None); } } }
fn thread() -> u64 { unsafe { windows::Win32::System::Threading::GetCurrentThreadId() as u64 } }
struct Waking { id: u64, sh: Arc<Shared> }
impl Wake for Waking { fn wake(self: Arc<Self>) { self.wake_by_ref() } fn wake_by_ref(self: &Arc<Self>) { self.sh.ready.lock().unwrap().push_back(self.id); if self.sh.thread.load(Relaxed) != thread() { self.sh.poke(); } } }
type Task = Pin<Box<dyn Future<Output = ()>>>;
struct Local { sh: Arc<Shared>, tasks: RefCell<HashMap<u64, (Task, Waker)>>, next: Cell<u64>, timers: RefCell<BinaryHeap<Reverse<(Instant, u64)>>>, sleeping: RefCell<HashMap<u64, Waker>>, stop: Cell<bool>, free: RefCell<Vec<Box<[u8]>>> }
thread_local! { static L: RefCell<Option<Rc<Local>>> = const { RefCell::new(None) }; }
fn cur() -> Rc<Local> { L.with(|l| l.borrow().clone().expect("no loop here")) }

/// one thread with its connections; it ends when `stop` is called
#[derive(Clone)] pub struct Loop(Arc<Shared>);
impl Loop {
    pub fn start() -> Loop { let port = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }.map_or(0, |h| h.0 as isize); let sh = Arc::new(Shared { port, ready: Mutex::default(), calls: Mutex::default(), thread: AtomicU64::new(0) }); let s2 = sh.clone(); go(move || { s2.thread.store(thread(), Relaxed); let l = Rc::new(Local { sh: s2, tasks: RefCell::default(), next: Cell::new(1), timers: RefCell::default(), sleeping: RefCell::default(), stop: Cell::new(false), free: RefCell::default() }); L.with(|x| *x.borrow_mut() = Some(l.clone())); l.run(); let t = std::mem::take(&mut *l.tasks.borrow_mut()); drop(t); l.sleeping.borrow_mut().clear(); l.drain(); L.with(|x| *x.borrow_mut() = None); }); Loop(sh) }
    /// (any thread) runs there
    pub fn call(&self, f: impl FnOnce() + Send + 'static) { self.0.calls.lock().unwrap().push(Box::new(f)); self.0.poke(); }
    /// (another thread) runs there, and gives the answer
    pub fn ask<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Option<T> { let (t, r) = std::sync::mpsc::channel(); self.call(move || { let _ = t.send(f()); }); r.recv_timeout(Duration::from_secs(5)).ok() }
    pub fn stop(&self) { self.call(|| cur().stop.set(true)); }
}
impl Local {
    fn run(&self) {
        while !self.stop.get() {
            let calls = std::mem::take(&mut *self.sh.calls.lock().unwrap()); for f in calls { f(); }
            for _ in 0..256 { let Some(id) = self.sh.ready.lock().unwrap().pop_front() else { break }; let t = self.tasks.borrow_mut().remove(&id); if let Some((mut f, w)) = t { if f.as_mut().poll(&mut Context::from_waker(&w)).is_pending() { self.tasks.borrow_mut().insert(id, (f, w)); } } }
            let now = Instant::now(); let mut wait = u32::MAX; loop { let t = self.timers.borrow().peek().map(|x| x.0); let Some((at, id)) = t else { break }; if at > now { wait = (at - now).as_millis() as u32 + 1; break; } self.timers.borrow_mut().pop(); let w = self.sleeping.borrow_mut().remove(&id); if let Some(w) = w { w.wake(); } } if !self.sh.ready.lock().unwrap().is_empty() { wait = 0; } self.look(wait);
        }
    }
    fn look(&self, wait: u32) -> usize { let mut e = [OVERLAPPED_ENTRY::default(); 64]; let mut n = 0u32; if unsafe { GetQueuedCompletionStatusEx(self.sh.h(), &mut e, &mut n, wait, false) }.is_err() { return 0; } for x in &e[..n as usize] { if x.lpOverlapped.is_null() { continue; } unsafe { let op = x.lpOverlapped as *mut Op; (*op).done.set(true); if (*op).gone.get() { drop(Box::from_raw(op)); } else { let w = (*op).w.borrow_mut().take(); if let Some(w) = w { w.wake(); } } } } n as usize }
    /// what Windows still holds of us has to come back before the memory is given away
    fn drain(&self) { while PENDING.with(|p| p.get()) > 0 { if self.look(400) == 0 { break; } } unsafe { let _ = CloseHandle(self.sh.h()); } }
}
thread_local! { static PENDING: Cell<usize> = const { Cell::new(0) }; }
/// (on the loop) goes on by itself
pub fn spawn(f: impl Future<Output = ()> + 'static) { let l = cur(); let id = l.next.get(); l.next.set(id + 1); let w = Waker::from(Arc::new(Waking { id, sh: l.sh.clone() })); l.tasks.borrow_mut().insert(id, (Box::pin(f), w)); l.sh.ready.lock().unwrap().push_back(id); }

// ---------- waiting ----------
pub struct Sleep { at: Instant, id: u64 }
pub fn sleep(ms: u64) -> Sleep { Sleep { at: Instant::now() + Duration::from_millis(ms), id: 0 } }
impl Future for Sleep { type Output = (); fn poll(mut self: Pin<&mut Self>, c: &mut Context) -> Poll<()> { if Instant::now() >= self.at { return Poll::Ready(()); } let l = cur(); if self.id == 0 { self.id = l.next.get(); l.next.set(self.id + 1); l.timers.borrow_mut().push(Reverse((self.at, self.id))); } l.sleeping.borrow_mut().insert(self.id, c.waker().clone()); Poll::Pending } }
impl Drop for Sleep { fn drop(&mut self) { if self.id != 0 { L.with(|l| if let Ok(l) = l.try_borrow() { if let Some(l) = l.as_ref() { l.sleeping.borrow_mut().remove(&self.id); } }); } } }
/// None when time is up
pub async fn within<F: Future>(ms: u64, f: F) -> Option<F::Output> { let mut f = pin!(f); let mut s = pin!(sleep(ms)); poll_fn(|c| { if let Poll::Ready(v) = f.as_mut().poll(c) { return Poll::Ready(Some(v)); } if s.as_mut().poll(c).is_ready() { return Poll::Ready(None); } Poll::Pending }).await }
/// both to their end
pub async fn both(a: impl Future<Output = ()>, b: impl Future<Output = ()>) { let (mut a, mut b) = (pin!(a), pin!(b)); let (mut x, mut y) = (false, false); poll_fn(|c| { if !x && a.as_mut().poll(c).is_ready() { x = true; } if !y && b.as_mut().poll(c).is_ready() { y = true; } if x && y { Poll::Ready(()) } else { Poll::Pending } }).await }
/// somebody says when to go on
#[derive(Default, Clone)] pub struct Bell(Rc<(Cell<bool>, RefCell<Option<Waker>>)>);
impl Bell { pub fn ring(&self) { self.0 .0.set(true); if let Some(w) = self.0 .1.borrow_mut().take() { w.wake(); } } /** until it rang; it can ring again */ pub async fn wait(&self) { poll_fn(|c| if self.0 .0.replace(false) { Poll::Ready(()) } else { *self.0 .1.borrow_mut() = Some(c.waker().clone()); Poll::Pending }).await } }
/// something slow on a thread of its own
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T { let st: Arc<Mutex<(Option<T>, Option<Waker>)>> = Arc::new(Mutex::new((None, None))); let s2 = st.clone(); go(move || { let v = f(); let mut g = s2.lock().unwrap(); g.0 = Some(v); let w = g.1.take(); drop(g); if let Some(w) = w { w.wake(); } }); poll_fn(move |c| { let mut g = st.lock().unwrap(); match g.0.take() { Some(v) => Poll::Ready(v), None => { g.1 = Some(c.waker().clone()); Poll::Pending } } }).await }

// ---------- memory for data on its way ----------
pub const BUF: usize = 32768;
pub struct Buf { pub b: Box<[u8]>, pub at: usize, pub n: usize }
impl Buf { pub fn new() -> Buf { Buf { b: cur().free.borrow_mut().pop().unwrap_or_else(|| vec![0u8; BUF].into_boxed_slice()), at: 0, n: 0 } } pub fn data(&self) -> &[u8] { &self.b[self.at..self.at + self.n] } }
impl Drop for Buf { fn drop(&mut self) { if self.b.len() != BUF { return; } let b = std::mem::take(&mut self.b); L.with(|l| if let Ok(l) = l.try_borrow() { if let Some(l) = l.as_ref() { let mut f = l.free.borrow_mut(); if f.len() < 32 { f.push(b); } } }); } }

// ---------- sockets ----------
#[repr(C)] struct Op { ov: OVERLAPPED, s: SOCKET, done: Cell<bool>, gone: Cell<bool>, w: RefCell<Option<Waker>>, buf: Option<Buf>, name: SOCKADDR_INET, len: i32, flags: u32, _count: Count }
struct Count; impl Count { fn new() -> Count { PENDING.with(|p| p.set(p.get() + 1)); Count } } impl Drop for Count { fn drop(&mut self) { let _ = PENDING.try_with(|p| p.set(p.get().saturating_sub(1))); } }
struct Doing(*mut Op);
impl Doing { fn new(s: SOCKET, buf: Option<Buf>) -> Doing { Doing(Box::into_raw(Box::new(Op { ov: OVERLAPPED::default(), s, done: Cell::new(false), gone: Cell::new(false), w: RefCell::new(None), buf, name: SOCKADDR_INET::default(), len: size_of::<SOCKADDR_INET>() as i32, flags: 0, _count: Count::new() }))) }
    /// r: what the call gave. False: it will never be reported
    fn began(&self, r: i32, skip: bool) -> io::Result<()> { unsafe { if r == 0 { if skip { (*self.0).done.set(true); } return Ok(()); } let e = WSAGetLastError(); if e == WSA_IO_PENDING { return Ok(()); } (*self.0).done.set(true); Err(io::Error::from_raw_os_error(e.0)) } } }
impl Future for Doing { type Output = io::Result<(usize, Option<Buf>, SOCKADDR_INET)>; fn poll(self: Pin<&mut Self>, c: &mut Context) -> Poll<Self::Output> { unsafe { let p = self.0; let op = &mut *p; if !op.done.get() { *op.w.borrow_mut() = Some(c.waker().clone()); return Poll::Pending; } let (mut n, mut f) = (0u32, 0u32); let r = WSAGetOverlappedResult(op.s, &op.ov, &mut n, false, &mut f); let e = WSAGetLastError(); let b = op.buf.take(); Poll::Ready(match r { Ok(()) => Ok((n as usize, b, op.name)), Err(_) => { drop(b); Err(io::Error::from_raw_os_error(e.0)) } }) } } }
impl Drop for Doing { fn drop(&mut self) { unsafe { if (*self.0).done.get() { drop(Box::from_raw(self.0)); } else { (*self.0).gone.set(true); let _ = CancelIoEx(HANDLE((*self.0).s.0 as *mut c_void), Some(&(*self.0).ov)); } } } }

fn inet(a: &SocketAddr) -> (SOCKADDR_INET, i32) { let mut s = SOCKADDR_INET::default(); match a { SocketAddr::V4(v) => { s.Ipv4 = SOCKADDR_IN { sin_family: AF_INET, sin_port: v.port().to_be(), sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(v.ip().octets()) } }, ..Default::default() }; (s, size_of::<SOCKADDR_IN>() as i32) } SocketAddr::V6(v) => { s.Ipv6 = SOCKADDR_IN6 { sin6_family: AF_INET6, sin6_port: v.port().to_be(), sin6_addr: IN6_ADDR { u: IN6_ADDR_0 { Byte: v.ip().octets() } }, ..Default::default() }; (s, size_of::<SOCKADDR_IN6>() as i32) } } }
fn addr(s: &SOCKADDR_INET) -> SocketAddr { unsafe { if s.si_family == AF_INET6 { SocketAddr::new(IpAddr::V6(Ipv6Addr::from(s.Ipv6.sin6_addr.u.Byte)), u16::from_be(s.Ipv6.sin6_port)) } else { SocketAddr::new(IpAddr::V4(Ipv4Addr::from(s.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes())), u16::from_be(s.Ipv4.sin_port)) } } }
pub enum Got { N(usize), Wait, End }
/// belongs to the loop it was made on
pub struct Sock { pub s: SOCKET, skip: bool, shut: Cell<bool> }
impl Drop for Sock { fn drop(&mut self) { self.close(); } }
fn last() -> io::Error { io::Error::from_raw_os_error(unsafe { WSAGetLastError() }.0) }
impl Sock {
    /// takes over a socket and puts it on this loop
    pub fn adopt(s: SOCKET) -> io::Result<Sock> { unsafe { let h = HANDLE(s.0 as *mut c_void); if CreateIoCompletionPort(h, Some(cur().sh.h()), 1, 0).is_err() { closesocket(s); return Err(io::Error::last_os_error()); } let skip = SetFileCompletionNotificationModes(h, 1).is_ok(); let mut on = 1u32; ioctlsocket(s, FIONBIO, &mut on); Ok(Sock { s, skip, shut: Cell::new(false) }) } }
    fn new(v6: bool, udp: bool) -> io::Result<Sock> { unsafe { let s = WSASocketW(if v6 { AF_INET6 } else { AF_INET }.0 as i32, if udp { SOCK_DGRAM } else { SOCK_STREAM }.0, if udp { IPPROTO_UDP } else { IPPROTO_TCP }.0, None, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT).map_err(|_| last())?; let k = Sock::adopt(s)?; if udp { let (mut n, no) = (0u32, 0u32); WSAIoctl(s, SIO_UDP_CONNRESET, Some(&no as *const _ as *const c_void), 4, None, 0, &mut n, None, None); } else { k.opt(IPPROTO_TCP.0, TCP_NODELAY, 1); } Ok(k) } } // Windows reports "port unreachable" on the next receive of a UDP socket; that must not end anything
    pub fn tcp(v6: bool) -> io::Result<Sock> { Sock::new(v6, false) }
    pub fn udp(v6: bool) -> io::Result<Sock> { Sock::new(v6, true) }
    pub fn opt(&self, level: i32, name: i32, v: i32) { unsafe { setsockopt(self.s, level, name, Some(&v.to_ne_bytes())); } }
    /// only this card, whatever the routing table says
    pub fn pin(&self, v6: bool, index: u32) { if index != 0 { if v6 { self.opt(IPPROTO_IPV6.0, IPV6_UNICAST_IF, index as i32) } else { self.opt(IPPROTO_IP.0, IP_UNICAST_IF, index.to_be() as i32) } } }
    pub fn bind(&self, a: SocketAddr) -> io::Result<()> { let (s, n) = inet(&a); if unsafe { bind(self.s, &s as *const _ as *const SOCKADDR, n) } != 0 { return Err(last()); } Ok(()) }
    pub fn local(&self) -> Option<SocketAddr> { let mut s = SOCKADDR_INET::default(); let mut n = size_of::<SOCKADDR_INET>() as i32; (unsafe { getsockname(self.s, &mut s as *mut _ as *mut SOCKADDR, &mut n) } == 0).then(|| addr(&s)) }
    pub fn close(&self) { if !self.shut.replace(true) { unsafe { closesocket(self.s); } } }
    pub fn closed(&self) -> bool { self.shut.get() }
    /// no waiting for what is still queued
    pub fn drop_now(&self) { let l = LINGER { l_onoff: 1, l_linger: 0 }; unsafe { setsockopt(self.s, SOL_SOCKET, SO_LINGER, Some(std::slice::from_raw_parts(&l as *const _ as *const u8, size_of::<LINGER>()))); } self.close(); }
    pub fn done_sending(&self) { unsafe { shutdown(self.s, SD_SEND); } }
    pub async fn connect(&self, a: SocketAddr) -> io::Result<()> {
        static F: OnceLock<usize> = OnceLock::new(); let f = *F.get_or_init(|| unsafe { let mut p = 0usize; let mut n = 0u32; let id = WSAID_CONNECTEX; WSAIoctl(self.s, SIO_GET_EXTENSION_FUNCTION_POINTER, Some(&id as *const _ as *const c_void), 16, Some(&mut p as *mut _ as *mut c_void), 8, &mut n, None, None); p }); if f == 0 { return Err(io::Error::other("no ConnectEx")); }
        let (n, len) = inet(&a); let op = Doing::new(self.s, None); unsafe { let f: unsafe extern "system" fn(SOCKET, *const SOCKADDR, i32, *const c_void, u32, *mut u32, *mut OVERLAPPED) -> windows::core::BOOL = std::mem::transmute(f); (*op.0).name = n; let ok = f(self.s, &(*op.0).name as *const _ as *const SOCKADDR, len, std::ptr::null(), 0, std::ptr::null_mut(), &mut (*op.0).ov); op.began(if ok.as_bool() { 0 } else { -1 }, self.skip)?; } op.await?; unsafe { setsockopt(self.s, SOL_SOCKET, SO_UPDATE_CONNECT_CONTEXT, None); } Ok(())
    }
    /// Comes back when there is something, or when it is over. It needs no buffer meanwhile
    pub async fn readable(&self) -> bool { let op = Doing::new(self.s, None); unsafe { let b = [WSABUF { len: 0, buf: PSTR(std::ptr::null_mut()) }]; let r = WSARecv(self.s, &b, None, &mut (*op.0).flags, Some(&mut (*op.0).ov), None); if op.began(r, self.skip).is_err() { return false; } } op.await.is_ok() }
    /// what is there right now
    pub fn recv(&self, b: &mut [u8]) -> Got { let n = unsafe { recv(self.s, b, SEND_RECV_FLAGS(0)) }; if n > 0 { Got::N(n as usize) } else if n < 0 && unsafe { WSAGetLastError() } == WSAEWOULDBLOCK { Got::Wait } else { Got::End } }
    pub async fn read(&self, b: &mut [u8]) -> io::Result<()> { let mut at = 0; while at < b.len() { match self.recv(&mut b[at..]) { Got::N(n) => at += n, Got::Wait => if !self.readable().await { return Err(io::ErrorKind::ConnectionAborted.into()); }, Got::End => return Err(io::ErrorKind::UnexpectedEof.into()) } } Ok(()) }
    /// All of it. direct: only Windows' own way, which with an empty send buffer ends when the data has arrived at the other side
    pub async fn send(&self, mut b: Buf, direct: bool) -> io::Result<()> {
        if !direct { let n = unsafe { send(self.s, b.data(), SEND_RECV_FLAGS(0)) }; if n < 0 && unsafe { WSAGetLastError() } != WSAEWOULDBLOCK { return Err(last()); } let n = n.max(0) as usize; if n >= b.n { return Ok(()); } b.at += n; b.n -= n; }
        let w = [WSABUF { len: b.n as u32, buf: PSTR(b.b[b.at..].as_mut_ptr()) }]; let want = b.n; let op = Doing::new(self.s, Some(b)); unsafe { let r = WSASend(self.s, &w, None, 0, Some(&mut (*op.0).ov), None); op.began(r, self.skip)?; } let (n, ..) = op.await?; if n < want { return Err(io::ErrorKind::WriteZero.into()); } Ok(())
    }
    pub async fn write(&self, d: &[u8]) -> io::Result<()> { let mut b = Buf::new(); b.b[..d.len()].copy_from_slice(d); b.n = d.len(); self.send(b, false).await }
    /// the next packet and who sent it. Too large for the buffer: an error that says so
    pub async fn packet(&self, mut b: Buf) -> io::Result<(Buf, usize, SocketAddr)> { let from = b.at; let w = [WSABUF { len: (b.b.len() - from) as u32, buf: PSTR(b.b[from..].as_mut_ptr()) }]; let op = Doing::new(self.s, Some(b)); unsafe { let o = &mut *op.0; let r = WSARecvFrom(self.s, &w, None, &mut o.flags, Some(&mut o.name as *mut _ as *mut SOCKADDR), Some(&mut o.len), Some(&mut o.ov), None); op.began(r, self.skip)?; } let (n, b, a) = op.await?; Ok((b.unwrap(), n, addr(&a))) }
    pub fn send_to(&self, d: &[u8], a: SocketAddr) -> bool { let (s, n) = inet(&a); unsafe { sendto(self.s, d, 0, &s as *const _ as *const SOCKADDR, n) >= 0 } }
}
/// a buffer of another size, for packets
pub fn small(n: usize) -> Buf { Buf { b: vec![0u8; n].into_boxed_slice(), at: 0, n: 0 } }
