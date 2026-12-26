//! The Windows Filtering Platform, the engine below Windows Firewall. Everything is added in a *dynamic* session: when V2Link closes or
//! crashes, Windows takes the filters away by itself, so the PC can never be left without internet. Needs administrator rights.
use super::sys::{from_wide, go, log, wide};
use crate::logic::parser::Res;
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Mutex, OnceLock, RwLock};
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows::Win32::Storage::FileSystem::*;

/// What a filter matches. Conditions on the same field are "any of", different fields are "all of"
#[derive(Clone)] pub enum C { App(String), RPort(u16), Proto(u8), Loop, RNet(&'static str), LIp(String) }
pub struct Rule { pub out: bool, /** 0 (last) to 15 (first) */ pub weight: u8, pub block: bool, pub tag: &'static str, pub conds: Vec<C> }
/// one blocked connection, as Windows reports it
pub struct Stopped { pub path: String, pub proto: String, pub ip: Option<IpAddr>, pub port: u16, pub inbound: bool, pub loopback: bool, pub tag: &'static str }
type Tags = HashMap<u64, (&'static str, bool)>;
/// Windows reports a blocked attempt a moment later; by then the rules may have changed, so the last few sets are remembered
static TAGS: RwLock<Option<(Tags, VecDeque<Tags>)>> = RwLock::new(None);
static Q: OnceLock<SyncSender<Stopped>> = OnceLock::new();

pub struct Wfp { h: HANDLE, sub: HANDLE, layer: GUID, ids: Vec<u64> }
unsafe impl Send for Wfp {}
fn check(r: u32, what: &str) -> Res<()> { match r { 0 => Ok(()), 5 => Err("App approval needs administrator rights. Use “Restart as administrator”.".into()), 0x6D9 | 1062 => Err("The Windows service “Base Filtering Engine” is not running. Start it, then try again.".into()), r => Err(format!("Windows could not {what} (0x{r:08X}).")) } }
struct Words(Vec<Vec<u16>>);
impl Words { fn show(&mut self, a: &str) -> FWPM_DISPLAY_DATA0 { self.0.push(wide(a)); let p = PWSTR(self.0.last_mut().unwrap().as_mut_ptr()); FWPM_DISPLAY_DATA0 { name: p, description: PWSTR::null() } } }
const LAYERS: [(GUID, bool, bool); 4] = [(FWPM_LAYER_ALE_AUTH_CONNECT_V4, false, false), (FWPM_LAYER_ALE_AUTH_CONNECT_V6, true, false), (FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, false, true), (FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6, true, true)];

impl Wfp {
    /// seen: called for every connection that one of our own filters stopped
    pub fn start(seen: fn(Stopped)) -> Res<Wfp> {
        Q.get_or_init(|| { let (t, r) = sync_channel::<Stopped>(4096); go(move || { while let Ok(d) = r.recv() { seen(d); } }); t }); let mut w = Words(vec![]);
        unsafe {
            let mut me = Wfp { h: HANDLE::default(), sub: HANDLE::default(), layer: GUID::from_u128(crate::logic::common::rnd() as u128 | (crate::logic::common::now() as u128) << 64), ids: vec![] };
            let ses = FWPM_SESSION0 { displayData: w.show("V2Link App Approval"), flags: FWPM_SESSION_FLAG_DYNAMIC, txnWaitTimeoutInMSec: 10_000, ..Default::default() }; check(FwpmEngineOpen0(PCWSTR::null(), 10, None, Some(&ses), &mut me.h), "open the Windows filter engine")?;
            let sl = FWPM_SUBLAYER0 { subLayerKey: me.layer, displayData: w.show("V2Link"), weight: 0xFFFF, ..Default::default() }; check(FwpmSubLayerAdd0(me.h, &sl, None), "add the V2Link filter layer")?;
            let on = FWP_VALUE0 { r#type: FWP_UINT32, Anonymous: FWP_VALUE0_0 { uint32: 1 } }; let _ = FwpmEngineSetOption0(me.h, FWPM_ENGINE_COLLECT_NET_EVENTS, &on); // Windows reports what it blocks when this is on (it usually is)
            let mut tpl = FWPM_NET_EVENT_ENUM_TEMPLATE0::default(); let sub = FWPM_NET_EVENT_SUBSCRIPTION0 { enumTemplate: &mut tpl, ..Default::default() }; let r = FwpmNetEventSubscribe1(me.h, &sub, Some(event), None, &mut me.sub); if r != 0 { log(format!("Filter events are not available: 0x{r:08X}")); } Ok(me)
        }
    }
    /// puts these rules in place of the ones before, in one step (there is no moment without rules)
    pub fn replace(&mut self, rules: &[Rule]) -> Res<usize> {
        let (mut ids, mut tags) = (vec![], Tags::new());
        unsafe {
            check(FwpmTransactionBegin0(self.h, 0), "change the filters")?;
            let r = (|| -> Res<()> {
                for i in &self.ids { FwpmFilterDeleteById0(self.h, *i); }
                for r in rules { for (key, v6, inbound) in LAYERS {
                    if r.out && inbound { continue; } let mut k = Keep::default(); if !k.fill(&r.conds, v6) { continue; } let mut w = Words(vec![]);
                    let f = FWPM_FILTER0 { displayData: w.show(&format!("V2Link · {}", r.tag)), flags: if r.block { FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT } else { FWPM_FILTER_FLAGS(0) }, layerKey: key, subLayerKey: self.layer, weight: FWP_VALUE0 { r#type: FWP_UINT8, Anonymous: FWP_VALUE0_0 { uint8: r.weight } }, numFilterConditions: k.l.len() as u32, filterCondition: if k.l.is_empty() { std::ptr::null_mut() } else { k.l.as_mut_ptr() }, action: FWPM_ACTION0 { r#type: if r.block { FWP_ACTION_BLOCK } else { FWP_ACTION_PERMIT }, ..Default::default() }, ..Default::default() }; // the flag: nobody else may turn our block into an allow
                    let mut id = 0u64; check(FwpmFilterAdd0(self.h, &f, None, Some(&mut id)), &format!("add a filter ({})", r.tag))?; ids.push(id); if r.block { tags.insert(id, (r.tag, inbound)); }
                } } check(FwpmTransactionCommit0(self.h), "save the filters")
            })(); if r.is_err() { FwpmTransactionAbort0(self.h); return r.map(|_| 0); }
        }
        let mut g = TAGS.write().unwrap(); let t = g.get_or_insert_default(); let old = std::mem::replace(&mut t.0, tags); t.1.push_back(old); while t.1.len() > 6 { t.1.pop_front(); } self.ids = ids; Ok(self.ids.len())
    }
}
impl Drop for Wfp { fn drop(&mut self) { unsafe { if self.h.is_invalid() || self.h.0.is_null() { return; } if !self.sub.0.is_null() { FwpmNetEventUnsubscribe0(self.h, self.sub); } FwpmEngineClose0(self.h); } } } // the session ends here: every filter goes with it

/// the conditions of one filter, and the memory they point into
#[derive(Default)] struct Keep { l: Vec<FWPM_FILTER_CONDITION0>, data: Vec<Vec<u8>>, blobs: Vec<Box<FWP_BYTE_BLOB>>, v4: Vec<Box<FWP_V4_ADDR_AND_MASK>>, v6: Vec<Box<FWP_V6_ADDR_AND_MASK>> }
impl Keep {
    /// false: the rule can’t match on this layer. An IPv4 range on an IPv6 layer must not become "match everything"
    fn fill(&mut self, conds: &[C], v6: bool) -> bool {
        let (mut need, mut have) = (HashSet::new(), HashSet::new());
        for c in conds {
            let mut m = FWP_MATCH_EQUAL; let (field, v): (GUID, Option<FWP_CONDITION_VALUE0>) = match c {
                C::App(p) => (FWPM_CONDITION_ALE_APP_ID, app_id(p).map(|d| { self.data.push(d); let d = self.data.last_mut().unwrap(); self.blobs.push(Box::new(FWP_BYTE_BLOB { size: d.len() as u32, data: d.as_mut_ptr() })); FWP_CONDITION_VALUE0 { r#type: FWP_BYTE_BLOB_TYPE, Anonymous: FWP_CONDITION_VALUE0_0 { byteBlob: &mut **self.blobs.last_mut().unwrap() } } })),
                C::RPort(p) => (FWPM_CONDITION_IP_REMOTE_PORT, Some(FWP_CONDITION_VALUE0 { r#type: FWP_UINT16, Anonymous: FWP_CONDITION_VALUE0_0 { uint16: *p } })), C::Proto(p) => (FWPM_CONDITION_IP_PROTOCOL, Some(FWP_CONDITION_VALUE0 { r#type: FWP_UINT8, Anonymous: FWP_CONDITION_VALUE0_0 { uint8: *p } })),
                C::Loop => { m = FWP_MATCH_FLAGS_ALL_SET; (FWPM_CONDITION_FLAGS, Some(FWP_CONDITION_VALUE0 { r#type: FWP_UINT32, Anonymous: FWP_CONDITION_VALUE0_0 { uint32: FWP_CONDITION_FLAG_IS_LOOPBACK } })) } C::RNet(s) => (FWPM_CONDITION_IP_REMOTE_ADDRESS, self.net(s, v6)), C::LIp(s) => (FWPM_CONDITION_IP_LOCAL_ADDRESS, self.net(s, v6)),
            }; need.insert(field.to_u128()); let Some(v) = v else { continue }; have.insert(field.to_u128()); self.l.push(FWPM_FILTER_CONDITION0 { fieldKey: field, matchType: m, conditionValue: v });
        } self.l.sort_by_key(|c| c.fieldKey.to_u128()); need == have // the same fields next to each other
    }
    fn net(&mut self, s: &str, v6: bool) -> Option<FWP_CONDITION_VALUE0> {
        let (ip, n) = s.split_once('/').map_or((s, None), |x| (x.0, x.1.parse::<u8>().ok()));
        match ip.parse::<IpAddr>().ok()? { IpAddr::V4(a) if !v6 => { let n = n.unwrap_or(32); let mask = if n == 0 { 0 } else { u32::MAX << (32 - n) }; self.v4.push(Box::new(FWP_V4_ADDR_AND_MASK { addr: u32::from(a) & mask, mask })); Some(FWP_CONDITION_VALUE0 { r#type: FWP_V4_ADDR_MASK, Anonymous: FWP_CONDITION_VALUE0_0 { v4AddrMask: &mut **self.v4.last_mut().unwrap() } }) } IpAddr::V6(a) if v6 => { self.v6.push(Box::new(FWP_V6_ADDR_AND_MASK { addr: a.octets(), prefixLength: n.unwrap_or(128) })); Some(FWP_CONDITION_VALUE0 { r#type: FWP_V6_ADDR_MASK, Anonymous: FWP_CONDITION_VALUE0_0 { v6AddrMask: &mut **self.v6.last_mut().unwrap() } }) } _ => None }
    }
}
/// Windows' identifier of a program: its device path in small letters
fn app_id(path: &str) -> Option<Vec<u8>> {
    static M: Mutex<Option<HashMap<String, Option<Vec<u8>>>>> = Mutex::new(None); let k = path.to_lowercase(); if let Some(x) = M.lock().unwrap().get_or_insert_default().get(&k) { return x.clone(); }
    let v = unsafe { let mut b: *mut FWP_BYTE_BLOB = std::ptr::null_mut(); let w = wide(path); if k != "system" && FwpmGetAppIdFromFileName0(PCWSTR(w.as_ptr()), &mut b) == 0 && !b.is_null() { let v = std::slice::from_raw_parts((*b).data, (*b).size as usize).to_vec(); FwpmFreeMemory0(&mut b as *mut _ as *mut *mut _); Some(v) } else { (if k == "system" { Some("System".to_string()) } else { from_dos(path) }).map(|n| wide(&n).iter().flat_map(|c| c.to_le_bytes()).collect()) } }; M.lock().unwrap().get_or_insert_default().insert(k, v.clone()); v
}
unsafe extern "system" fn event(_: *mut std::ffi::c_void, e: *const FWPM_NET_EVENT2) {
    if e.is_null() || (*e).r#type != FWPM_NET_EVENT_TYPE_CLASSIFY_DROP { return; } let e = &*e; let d = e.Anonymous.classifyDrop; if d.is_null() { return; } let d = &*d; let tag = { let g = TAGS.read().unwrap(); let Some(t) = g.as_ref() else { return }; match t.0.get(&d.filterId).or_else(|| t.1.iter().rev().find_map(|x| x.get(&d.filterId))) { Some(x) => *x, None => return } }; // blocked by somebody else
    let h = &e.header; let f = h.flags; let proto = if f & 1 != 0 { h.ipProtocol } else { 0 }; let ip = (f & 4 != 0).then(|| if h.ipVersion == FWP_IP_VERSION_V6 { let a = Ipv6Addr::from(h.Anonymous2.remoteAddrV6.byteArray16); a.to_ipv4_mapped().map_or(IpAddr::V6(a), IpAddr::V4) } else { IpAddr::V4(Ipv4Addr::from(h.Anonymous2.remoteAddrV4)) });
    let path = if f & 32 != 0 && h.appId.size > 2 && !h.appId.data.is_null() { to_dos(&from_wide(std::slice::from_raw_parts(h.appId.data as *const u16, h.appId.size as usize / 2))) } else { String::new() };
    if let Some(q) = Q.get() { let _ = q.try_send(Stopped { path: if path.is_empty() { "System".into() } else { path }, proto: match proto { 6 => "TCP".into(), 17 => "UDP".into(), 1 | 58 => "ICMP".into(), n => n.to_string() }, ip, port: if f & 16 != 0 { h.remotePort } else { 0 }, inbound: tag.1, loopback: d.isLoopback.as_bool(), tag: tag.0 }); }
}

// ---------- \device\harddiskvolume3\… and C:\… ----------
fn drives() -> Vec<(String, String)> { let mut l = vec![]; for c in b'A'..=b'Z' { let n = format!("{}:", c as char); let w = wide(&n); let mut b = [0u16; 512]; if unsafe { QueryDosDeviceW(PCWSTR(w.as_ptr()), Some(&mut b)) } == 0 { continue; } let d = from_wide(&b); if !d.starts_with(r"\??\") && !l.iter().any(|x: &(String, String)| x.0.eq_ignore_ascii_case(&d)) { l.push((d, n)); } } l }
pub fn to_dos(nt: &str) -> String {
    static M: Mutex<Option<HashMap<String, String>>> = Mutex::new(None); if !nt.to_lowercase().starts_with(r"\device\") { return nt.into(); } if let Some(x) = M.lock().unwrap().get_or_insert_default().get(nt) { return x.clone(); }
    for (d, n) in drives() { if nt.len() > d.len() && nt.as_bytes()[d.len()] == b'\\' && nt.is_char_boundary(d.len()) && nt[..d.len()].eq_ignore_ascii_case(&d) { let p = real_case(&format!("{n}{}", &nt[d.len()..])); let mut g = M.lock().unwrap(); let m = g.get_or_insert_default(); if m.len() > 3000 { m.clear(); } m.insert(nt.into(), p.clone()); return p; } } nt.into()
}
fn from_dos(p: &str) -> Option<String> { if p.as_bytes().get(1) != Some(&b':') { return None; } drives().into_iter().find(|x| x.1.eq_ignore_ascii_case(&p[..2])).map(|x| format!("{}{}", x.0, &p[2..]).to_lowercase()) }
/// Windows reports programs in small letters; this gives back the real spelling (Discord.exe, not discord.exe)
pub fn real_case(p: &str) -> String {
    unsafe { let w = wide(p); let Ok(h) = CreateFileW(PCWSTR(w.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) else { return p.into() }; let mut b = [0u16; 1024]; let n = GetFinalPathNameByHandleW(h, &mut b, FILE_NAME_NORMALIZED) as usize; let _ = CloseHandle(h); if n == 0 || n >= b.len() { return p.into(); } let t = from_wide(&b); let t = t.strip_prefix(r"\\?\").unwrap_or(&t); if t.to_lowercase() == p.to_lowercase() { t.into() } else { p.into() } }
}
