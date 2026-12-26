//! What Windows knows about the Wi-Fi connection.
use super::links::Link;
use std::collections::BTreeMap;
use windows::core::GUID;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::*;
fn guid(id: &str) -> Option<GUID> { let h: String = id.chars().filter(|c| c.is_ascii_hexdigit()).collect(); u128::from_str_radix(&h, 16).ok().filter(|_| h.len() == 32).map(GUID::from_u128) }
fn with<T>(f: impl FnOnce(HANDLE) -> T) -> Option<T> { unsafe { let (mut v, mut h) = (0u32, HANDLE::default()); if WlanOpenHandle(2, None, &mut v, &mut h) != 0 { return None; } let r = f(h); WlanCloseHandle(h, None); Some(r) } }
pub fn fill(l: &mut Link) {
    let Some(id) = guid(&l.id) else { return }; with(|h| unsafe { let (mut n, mut p) = (0u32, std::ptr::null_mut()); if WlanQueryInterface(h, &id, wlan_intf_opcode_current_connection, None, &mut n, &mut p, None) == 0 { let a = &(*(p as *const WLAN_CONNECTION_ATTRIBUTES)).wlanAssociationAttributes; l.ssid = String::from_utf8_lossy(&a.dot11Ssid.ucSSID[..(a.dot11Ssid.uSSIDLength as usize).min(32)]).into_owned(); l.signal = a.wlanSignalQuality as i32; WlanFreeMemory(p); } p = std::ptr::null_mut(); if WlanQueryInterface(h, &id, wlan_intf_opcode_channel_number, None, &mut n, &mut p, None) == 0 { l.channel = *(p as *const u32); WlanFreeMemory(p); } });
}
/// how many networks around here use each channel → [(channel, how many, the strongest in dBm)]
#[allow(dead_code)] pub fn around(id: &str) -> Vec<(u32, usize, i32)> { let Some(id) = guid(id) else { return vec![] }; with(|h| unsafe { let mut m: BTreeMap<u32, (usize, i32)> = BTreeMap::new(); let mut p: *mut WLAN_BSS_LIST = std::ptr::null_mut(); if WlanGetNetworkBssList(h, &id, None, dot11_BSS_type_any, false, None, &mut p) == 0 { for e in std::slice::from_raw_parts((*p).wlanBssEntries.as_ptr(), (*p).dwNumberOfItems as usize) { let mhz = e.ulChCenterFrequency / 1000; let c = if mhz == 2484 { 14 } else if mhz < 2500 { (mhz - 2407) / 5 } else if mhz < 5925 { (mhz - 5000) / 5 } else { (mhz - 5950) / 5 }; let x = m.entry(c).or_insert((0, -200)); x.0 += 1; x.1 = x.1.max(e.lRssi); } WlanFreeMemory(p as *const _); } m.into_iter().map(|(c, x)| (c, x.0, x.1)).collect() }).unwrap_or_default() }
