//! Who signed a program. Only a valid signature counts; the check works offline.
use super::sys::{from_wide, wide};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use windows::core::{BOOL, GUID, PCWSTR};
use windows::Win32::Security::Cryptography::*;
#[repr(C)] struct File { size: u32, path: *const u16, h: *mut c_void, subject: *mut GUID }
#[repr(C)] struct Trust { size: u32, policy: *mut c_void, sip: *mut c_void, ui: u32, revocation: u32, choice: u32, file: *mut File, state: u32, data: *mut c_void, url: *mut u16, flags: u32, context: u32, settings: *mut c_void }
#[repr(C)] struct Signer { size: u32, at: [u32; 2], n: u32, chain: *mut Cert }
#[repr(C)] struct Cert { size: u32, cert: *const CERT_CONTEXT }
windows::core::link!("wintrust.dll" "system" fn WinVerifyTrust(h: isize, action: *mut GUID, data: *mut c_void) -> i32);
windows::core::link!("wintrust.dll" "system" fn WTHelperProvDataFromStateData(state: *mut c_void) -> *mut c_void);
windows::core::link!("wintrust.dll" "system" fn WTHelperGetProvSignerFromChain(data: *mut c_void, i: u32, counter: BOOL, j: u32) -> *mut Signer);
windows::core::link!("sfc.dll" "system" fn SfcIsFileProtected(rpc: *mut c_void, file: PCWSTR) -> BOOL);
/// "" = nobody vouches for it
pub fn of(path: &str) -> String {
    if path.is_empty() || path.eq_ignore_ascii_case("System") { return "Microsoft Windows".into(); } let Ok(m) = std::fs::metadata(path) else { return String::new() }; let k = format!("{}|{:?}|{}", path.to_lowercase(), m.modified().ok(), m.len());
    static M: Mutex<Option<HashMap<String, String>>> = Mutex::new(None); if let Some(x) = M.lock().unwrap().get_or_insert_default().get(&k) { return x.clone(); } let v = unsafe { read(path) }; M.lock().unwrap().get_or_insert_default().insert(k, v.clone()); v
}
unsafe fn read(path: &str) -> String {
    let w = wide(path); if SfcIsFileProtected(std::ptr::null_mut(), PCWSTR(w.as_ptr())).as_bool() { return "Microsoft Windows".into(); } // a file that Windows itself guards against changes
    let mut f = File { size: size_of::<File>() as u32, path: w.as_ptr(), h: std::ptr::null_mut(), subject: std::ptr::null_mut() }; let z = std::ptr::null_mut; let mut t = Trust { size: size_of::<Trust>() as u32, policy: z(), sip: z(), ui: 2, revocation: 0, choice: 1, file: &mut f, state: 1, data: z(), url: std::ptr::null_mut(), flags: 0x1000 | 0x10, context: 0, settings: z() }; // no network, no question about withdrawn certificates
    let mut g = GUID::from_u128(0x00AAC56B_CD44_11d0_8CC2_00C04FC295EE); let r = WinVerifyTrust(-1, &mut g, &mut t as *mut _ as *mut c_void); let mut name = String::new();
    if r == 0 { let d = WTHelperProvDataFromStateData(t.data); if !d.is_null() { let s = WTHelperGetProvSignerFromChain(d, 0, BOOL(0), 0); if !s.is_null() && (*s).n > 0 && !(*s).chain.is_null() { let mut b = [0u16; 256]; if CertGetNameStringW((*(*s).chain).cert, 4, 0, None, Some(&mut b)) > 1 { name = from_wide(&b); } } } } t.state = 2; WinVerifyTrust(-1, &mut g, &mut t as *mut _ as *mut c_void); name
}
