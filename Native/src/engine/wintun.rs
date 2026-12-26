//! A virtual network card (Wintun, the driver that Whole PC mode uses too). Needs administrator rights.
use super::sys::{core_dir, log, s, wide};
use crate::logic::parser::Res;
use std::ffi::c_void;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::{s as cs, GUID, PCSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows::Win32::Networking::WinSock::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::*;

type P = *mut c_void;
struct F { create: unsafe extern "system" fn(*const u16, *const u16, *const GUID) -> P, close: unsafe extern "system" fn(P), luid: unsafe extern "system" fn(P, *mut u64), start: unsafe extern "system" fn(P, u32) -> P, end: unsafe extern "system" fn(P), event: unsafe extern "system" fn(P) -> P, recv: unsafe extern "system" fn(P, *mut u32) -> *mut u8, free: unsafe extern "system" fn(P, *mut u8), room: unsafe extern "system" fn(P, u32) -> *mut u8, send: unsafe extern "system" fn(P, *mut u8) }
fn lib() -> Option<&'static F> {
    static L: OnceLock<Option<F>> = OnceLock::new(); if !core_dir().join("wintun.dll").exists() { return None; }
    L.get_or_init(|| unsafe { let n = wide(&s(&core_dir().join("wintun.dll"))); let h = LoadLibraryW(PCWSTR(n.as_ptr())).ok()?; let g = |n: PCSTR| GetProcAddress(h, n); macro_rules! f { ($n:literal) => { std::mem::transmute(g(cs!($n))?) } }
        Some(F { create: f!("WintunCreateAdapter"), close: f!("WintunCloseAdapter"), luid: f!("WintunGetAdapterLUID"), start: f!("WintunStartSession"), end: f!("WintunEndSession"), event: f!("WintunGetReadWaitEvent"), recv: f!("WintunReceivePacket"), free: f!("WintunReleaseReceivePacket"), room: f!("WintunAllocateSendPacket"), send: f!("WintunSendPacket") }) }).as_ref()
}
pub struct Wintun { f: &'static F, card: usize, ses: usize, luid: u64, stop: AtomicBool, put: Mutex<()>, read: Mutex<Option<std::thread::JoinHandle<()>>> }
impl Wintun {
    /// what Windows wants to send goes to `from`, on a thread of its own
    pub fn new(name: &str, id: u128, from: fn(&[u8])) -> Res<Arc<Wintun>> {
        let f = lib().ok_or("wintun.dll is missing. Open Settings → Engine and download it.")?; let (n, k, id) = (wide(name), wide("V2Link"), GUID::from_u128(id));
        unsafe {
            let card = (f.create)(n.as_ptr(), k.as_ptr(), &id); if card.is_null() { return Err(format!("Windows could not create the network card (error {}).", GetLastError().0)); } let ses = (f.start)(card, 0x10_0000); if ses.is_null() { let e = GetLastError().0; (f.close)(card); return Err(format!("Windows could not start the network card (error {e}).")); }
            let mut luid = 0; (f.luid)(card, &mut luid); let t = Arc::new(Wintun { f, card: card as usize, ses: ses as usize, luid, stop: AtomicBool::new(false), put: Mutex::new(()), read: Mutex::new(None) }); let w = t.clone();
            let h = std::thread::Builder::new().stack_size(256 << 10).spawn(move || { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL); w.reading(from) }).map_err(|e| e.to_string())?; *t.read.lock().unwrap() = Some(h); Ok(t)
        }
    }
    fn reading(&self, from: fn(&[u8])) {
        unsafe { let s = self.ses as P; let ev = HANDLE((self.f.event)(s)); while !self.stop.load(Relaxed) { let mut n = 0u32; let p = (self.f.recv)(s, &mut n); if p.is_null() { let e = GetLastError(); if e != ERROR_NO_MORE_ITEMS { if !self.stop.load(Relaxed) { log(format!("LAN network card closed (error {})", e.0)); } return; } WaitForSingleObject(ev, 5000); continue; } if n > 0 { from(std::slice::from_raw_parts(p, n as usize)); } (self.f.free)(s, p); } }
    }
    /// hands a packet to Windows, as if it came in from the network
    pub fn write(&self, d: &[u8]) { let _g = self.put.lock().unwrap(); if self.stop.load(Relaxed) { return; } unsafe { let p = (self.f.room)(self.ses as P, d.len() as u32); if p.is_null() { return; } std::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len()); (self.f.send)(self.ses as P, p); } } // no room: dropped, like a real card does
    pub fn close(&self) {
        if self.stop.swap(true, Relaxed) { return; } unsafe { let _ = SetEvent(HANDLE((self.f.event)(self.ses as P))); } if let Some(h) = self.read.lock().unwrap().take() { if h.thread().id() != std::thread::current().id() { let _ = h.join(); } } let _g = self.put.lock().unwrap(); unsafe { (self.f.end)(self.ses as P); (self.f.close)(self.card as P); }
    }
    /// the only address of the card
    pub fn address(&self, ip: Ipv4Addr, bits: u8) -> Res<()> {
        unsafe {
            let mut t: *mut MIB_UNICASTIPADDRESS_TABLE = std::ptr::null_mut(); let mut there = false; if GetUnicastIpAddressTable(AF_INET, &mut t).is_ok() { for i in 0..(*t).NumEntries as usize { let r = &*(*t).Table.as_ptr().add(i); if r.InterfaceLuid.Value != self.luid { continue; } if u32::from_be(r.Address.Ipv4.sin_addr.S_un.S_addr) == u32::from(ip) && r.OnLinkPrefixLength == bits { there = true; } else { let _ = DeleteUnicastIpAddressEntry(r); } } FreeMibTable(t as *const _); } if there { return Ok(()); }
            let mut r = MIB_UNICASTIPADDRESS_ROW::default(); InitializeUnicastIpAddressEntry(&mut r); r.InterfaceLuid = NET_LUID_LH { Value: self.luid }; r.Address.Ipv4.sin_family = AF_INET; r.Address.Ipv4.sin_addr.S_un.S_addr = u32::from(ip).to_be(); r.OnLinkPrefixLength = bits; r.DadState = IpDadStatePreferred; let e = CreateUnicastIpAddressEntry(&r); if e.is_ok() || e == ERROR_OBJECT_ALREADY_EXISTS { Ok(()) } else { Err(format!("Windows did not accept the address (error {}).", e.0)) }
        }
    }
    /// metric: low = Windows asks this card first ("who is there?" of games only goes to the first one)
    pub fn shape(&self, metric: u32, mtu: u32) { unsafe { let mut r = MIB_IPINTERFACE_ROW::default(); InitializeIpInterfaceEntry(&mut r); r.Family = AF_INET; r.InterfaceLuid = NET_LUID_LH { Value: self.luid }; if GetIpInterfaceEntry(&mut r).is_err() { return; } r.SitePrefixLength = 0; r.UseAutomaticMetric = 0; r.Metric = metric; r.NlMtu = mtu; let e = SetIpInterfaceEntry(&mut r); if e.is_err() { log(format!("LAN network card: Windows did not accept its settings (error {})", e.0)); } } }
}
