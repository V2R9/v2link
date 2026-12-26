//! Windows Defender Firewall. All rules V2Link makes are in the group "V2Link" (those of the kill switch in "V2Link Kill Switch"), so
//! they are easy to find and to remove. What is there is read from the registry, which costs nothing; Windows' own interface is only
//! loaded when something has to change. Needs administrator rights.
use super::sys::*;
use super::{guard, netstat, programs, setup::com, timer};
use crate::logic::json::*;
use crate::logic::parser::Res;
use crate::logic::text::file_name;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use windows::core::{Interface, BSTR};
use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::System::Com::*;

fn group() -> String { format!("V2Link{}", paths().suffix) } // the test copy never touches the real rules
fn ks_group() -> String { format!("V2Link Kill Switch{}", paths().suffix) }
const KEY: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
const ADMIN: &str = "Firewall changes need administrator rights. Use “Restart as administrator”.";
fn policy() -> Res<INetFwPolicy2> { unsafe { CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER) }.map_err(|e| format!("Windows Firewall does not answer: {}", e.message())) }
#[derive(Clone, Debug)] pub struct Has { pub name: String, pub group: String, pub inbound: bool, pub block: bool, pub on: bool, pub app: String, pub id: String }
/// all rules of Windows Firewall, as they are written in the registry
pub fn all() -> Vec<Has> { let l = reg_values(HKLM, KEY); l.into_iter().map(|(id, v)| { let mut h = Has { name: String::new(), group: String::new(), inbound: false, block: false, on: false, app: String::new(), id }; for p in v.split('|') { let Some((k, x)) = p.split_once('=') else { continue }; match k { "Name" => h.name = x.into(), "EmbedCtxt" => h.group = x.into(), "Dir" => h.inbound = x == "In", "Action" => h.block = x == "Block", "Active" => h.on = x == "TRUE", "App" => h.app = x.into(), _ => {} } } h }).collect() }
/// V2Link's own
pub fn list() -> Vec<Has> { let (a, b) = (group(), ks_group()); all().into_iter().filter(|h| h.group == a || h.group == b).collect() }

#[derive(Default, Clone)] enum What { #[default] No, Ips(String), App(String, String), Port(i32, String) }
struct Want { inbound: bool, what: What }
fn add(p: &INetFwPolicy2, name: &str, group: &str, w: &Want, block: bool, more: impl Fn(&INetFwRule) -> windows::core::Result<()>) -> Res<()> {
    let r = unsafe { (|| -> windows::core::Result<()> { let r: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?; let b = |s: &str| BSTR::from(s); r.SetName(&b(name))?; r.SetDescription(&b("Created by V2Link. Remove it from V2Link → Firewall."))?; r.SetGrouping(&b(group))?; r.SetDirection(if w.inbound { NET_FW_RULE_DIR_IN } else { NET_FW_RULE_DIR_OUT })?; r.SetAction(if block { NET_FW_ACTION_BLOCK } else { NET_FW_ACTION_ALLOW })?; r.SetProtocol(256)?; r.SetProfiles(0x7FFF_FFFF)?;
        match &w.what { What::Ips(l) => r.SetRemoteAddresses(&b(l))?, What::App(p, svc) => { r.SetApplicationName(&b(p))?; if !svc.is_empty() { r.SetServiceName(&b(svc))?; } } What::Port(proto, n) => { r.SetProtocol(*proto)?; r.SetLocalPorts(&b(n))?; } What::No => {} } more(&r)?; r.SetEnabled(VARIANT_TRUE)?; p.Rules()?.Add(&r) })() }; r.map_err(|e| format!("Windows Firewall refused “{name}”: {}", e.message()))
}
fn remove(p: &INetFwPolicy2, name: &str, times: usize) { unsafe { if let Ok(l) = p.Rules() { for _ in 0..times.max(1) { let _ = l.Remove(&BSTR::from(name)); } } } }

#[derive(Default, Clone)] pub struct Done { pub rules: usize, pub missing: Vec<String>, /** Windows Firewall is switched off */ pub off: bool }
struct Last { v: Value, files: Vec<String> }
static LAST: Mutex<Option<Last>> = Mutex::new(None);
/// Makes the rules match the lists of V2Link (ips, apps, ports). Rules that are right already stay untouched
pub fn sync(fw: &Value) -> Res<Done> {
    if !is_admin() { return Err(ADMIN.into()); } let mut last = LAST.lock().unwrap(); let on = |k: &str| fw.a(k).iter().filter(|x| x.get("enabled") != Some(&Value::Bool(false))).cloned().collect::<Vec<Value>>(); let mut want: BTreeMap<String, Want> = BTreeMap::new(); let (mut missing, mut files) = (vec![], vec![]);
    let mut rule = |name: &str, inbound: bool, content: &str, what: What| { let mut h = 2166136261u32; for c in format!("{}{}", if inbound { 1 } else { 2 }, content.to_lowercase()).encode_utf16() { h = (h ^ c as u32).wrapping_mul(16777619); } want.insert(format!("V2Link · {name} [{h:08x}]"), Want { inbound, what }); }; // the same content always has the same name
    let mut ips: Vec<String> = vec![]; for x in on("ips") { if let Some(a) = address(x.s("value")) { if !ips.contains(&a) { ips.push(a); } } } for c in ips.chunks(400) { let c = c.join(","); rule("Blocked IPs out", false, &c, What::Ips(c.clone())); rule("Blocked IPs in", true, &c, What::Ips(c.clone())); } // Windows takes about a thousand addresses per rule
    let mut seen = HashSet::new(); for a in on("apps") { let key = a.s("path"); if key.is_empty() || !seen.insert(key.to_lowercase()) || programs::essential(key) { continue; } let p = programs::path_of(key); let svc = programs::service_of(key); if !svc.is_empty() { for s in svc.split(',') { rule(&format!("Block {s} out"), false, &format!("{p}|{s}"), What::App(p.into(), s.into())); } continue; } let l = programs::files(p); if l.is_empty() { missing.push(key.to_string()); } for f in l { if files.iter().any(|x: &String| x.eq_ignore_ascii_case(&f)) { continue; } let n = file_name(&f); rule(&format!("Block {n} out"), false, &f, What::App(f.clone(), String::new())); rule(&format!("Block {n} in"), true, &f, What::App(f.clone(), String::new())); files.push(f); } }
    for x in on("ports") { let n = x.i("port"); if !(1..=65535).contains(&n) { continue; } let proto = first(&[&x.s("proto").to_uppercase(), "TCP"]); for p in if proto == "ANY" { vec!["TCP", "UDP"] } else { vec![proto.as_str()] } { rule(&format!("Close port {p} {n}"), true, &format!("{p}{n}"), What::Port(if p == "UDP" { 17 } else { 6 }, n.to_string())); } }
    let g = group(); let (mut have, mut gone): (HashSet<String>, HashMap<String, usize>) = Default::default(); for h in all().into_iter().filter(|h| h.group == g) { if want.contains_key(&h.name) && h.on && have.insert(h.name.clone()) { continue; } *gone.entry(h.name).or_default() += 1; } for n in gone.keys() { have.remove(n); }
    let fresh: Vec<&String> = want.keys().filter(|n| !have.contains(*n)).collect(); let (added, removed) = (fresh.len(), gone.len()); let mut off = false;
    if added + removed > 0 || !files.is_empty() { com(|| -> Res<()> { let p = policy()?; for (n, t) in &gone { remove(&p, n, t + 1); } for n in &fresh { add(&p, n, &g, &want[*n], true, |_| Ok(()))?; } unsafe { if let Ok(now) = p.CurrentProfileTypes() { for one in [1, 2, 4] { if now & one != 0 && p.get_FirewallEnabled(NET_FW_PROFILE_TYPE2(one)) == Ok(VARIANT_FALSE) { off = true; } } } } Ok(()) })?; }
    if let Err(e) = guard::hold("blocked", if off { files.clone() } else { vec![] }) { log(format!("[Firewall] {e}")); } // Windows Firewall is switched off: V2Link's own filter keeps the programs offline, as long as V2Link runs
    let cut = if added > 0 && !files.is_empty() { netstat::close(&files.iter().map(|f| f.to_lowercase()).collect()) } else { 0 }; if added + removed > 0 { log(format!("Firewall: {} rules, {added} new, {removed} removed{}{}", want.len(), if cut > 0 { format!(", {cut} open connections ended") } else { String::new() }, if off { ". Windows Firewall is switched off" } else { "" })); }
    let watch = last.is_none(); *last = Some(Last { v: fw.clone(), files }); if watch { timer::every("firewall", 300_000, || { again(); 300_000 }); } Ok(Done { rules: want.len(), missing, off })
}
/// a blocked program that was updated has a new folder: it stays blocked there too
fn again() { let v = { let g = LAST.lock().unwrap(); let Some(l) = g.as_ref() else { return }; let mut f: Vec<String> = vec![]; for a in l.v.a("apps").iter().filter(|x| x.get("enabled") != Some(&Value::Bool(false))) { let k = a.s("path"); if programs::service_of(k).is_empty() && !programs::essential(k) { for x in programs::files(k) { if !f.iter().any(|y| y.eq_ignore_ascii_case(&x)) { f.push(x); } } } } if f == l.files { return; } l.v.clone() }; let _ = sync(&v); }
/// 1.2.3.4, 1.2.3.0/24, 1.2.3.4-1.2.3.9 and the same with IPv6; None when it is none of them
pub fn address(t: &str) -> Option<String> { let t = t.trim(); let ip = |x: &str| x.trim().parse::<std::net::IpAddr>().ok(); if let Some((a, b)) = t.split_once('-') { return (ip(a).is_some() && ip(b).is_some()).then(|| format!("{}-{}", a.trim(), b.trim())); } let (a, n) = t.split_once('/').map_or((t, None), |x| (x.0, Some(x.1))); let v = ip(a)?; if let Some(n) = n { if n.parse::<u8>().ok()? > if v.is_ipv6() { 128 } else { 32 } { return None; } } Some(t.into()) }

/// Lets a program through in both directions. Windows itself adds block rules when somebody closes its question "allow this app?", and
/// those win over every other rule: friends can’t join. Returns how many of them were switched off
pub fn allow_program(exe: &str, title: &str) -> Res<usize> {
    if !is_admin() { return Err("Changing Windows Firewall needs administrator rights.".into()); } if !Path::new(exe).exists() { return Err(format!("The program was not found: {exe}")); } let mine = format!("V2Link game: {title}"); let l: Vec<Has> = all().into_iter().filter(|h| !h.app.is_empty() && programs::expand(&h.app).eq_ignore_ascii_case(exe)).collect(); let bad: HashSet<String> = l.iter().filter(|h| h.block && h.on && h.inbound).map(|h| h.name.clone()).collect(); let have = l.iter().any(|h| h.name == mine);
    com(|| -> Res<usize> { let p = policy()?; let mut n = 0; if !bad.is_empty() { unsafe { let e: windows::Win32::System::Ole::IEnumVARIANT = p.Rules().and_then(|r| r._NewEnum()).and_then(|u| u.cast()).map_err(|e| e.message())?; loop { let mut v = [windows::Win32::System::Variant::VARIANT::default()]; let mut got = 0; if e.Next(&mut v, &mut got).is_err() || got == 0 { break; } let Some(d) = (*v[0].Anonymous.Anonymous.Anonymous.pdispVal).clone() else { continue }; let Ok(r) = d.cast::<INetFwRule>() else { continue }; if r.Action() == Ok(NET_FW_ACTION_BLOCK) && r.Direction() == Ok(NET_FW_RULE_DIR_IN) && r.Enabled() == Ok(VARIANT_TRUE) && r.ApplicationName().map_or(false, |a| programs::expand(&String::from_utf16_lossy(&a)).eq_ignore_ascii_case(exe)) && r.SetEnabled(VARIANT_FALSE).is_ok() { n += 1; } } } } if !have { add(&p, &mine, "V2Link Games", &Want { inbound: true, what: What::App(exe.into(), String::new()) }, false, |_| Ok(()))?; } log(format!("Windows Firewall lets {} in{}", file_name(exe), if n > 0 { format!("; {n} block rule(s) switched off") } else { String::new() })); Ok(n) })
}

// ---------- the kill switch ----------
fn ks_file() -> std::path::PathBuf { paths().data.join("killswitch.json") }
pub fn kill_on() -> bool { ks_file().exists() }
const PROFILES: [(&str, i32); 3] = [("domainprofile", 1), ("privateprofile", 2), ("publicprofile", 4)];
/// Blocks everything that goes out, except: the engine (the tunnel), V2Link, its network card, the home network, DHCP, DNS if wanted, and
/// the programs you chose. How Windows Firewall was set before is remembered and put back later
pub fn kill_switch(on: bool, fw: &Value) -> Res<()> {
    if !is_admin() { return Err(ADMIN.into()); } let kg = ks_group();
    com(|| -> Res<()> {
        let p = policy()?; let mut n: HashMap<String, usize> = HashMap::new(); for h in all().into_iter().filter(|h| h.group == kg) { *n.entry(h.name).or_default() += 1; } let clean = |p: &INetFwPolicy2| for (x, t) in &n { remove(p, x, t + 1); }; let e = |e: windows::core::Error| e.message();
        if !on { clean(&p); if kill_on() { let old: Value = std::fs::read_to_string(ks_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null); for (k, bit) in PROFILES { let v = first(&[old.s(k), "blockinbound,allowoutbound"]); unsafe { p.put_DefaultOutboundAction(NET_FW_PROFILE_TYPE2(bit), if v.contains("blockoutbound") { NET_FW_ACTION_BLOCK } else { NET_FW_ACTION_ALLOW }).map_err(e)?; let _ = p.put_DefaultInboundAction(NET_FW_PROFILE_TYPE2(bit), if v.contains("allowinbound") { NET_FW_ACTION_ALLOW } else { NET_FW_ACTION_BLOCK }); } } let _ = std::fs::remove_file(ks_file()); } log("Kill switch off"); return Ok(()); }
        if !kill_on() { let mut o = Map::new(); for (k, bit) in PROFILES { let q = NET_FW_PROFILE_TYPE2(bit); unsafe { o.insert(k.into(), json!(format!("{},{}", if p.get_DefaultInboundAction(q) == Ok(NET_FW_ACTION_ALLOW) { "allowinbound" } else { "blockinbound" }, if p.get_DefaultOutboundAction(q) == Ok(NET_FW_ACTION_BLOCK) { "blockoutbound" } else { "allowoutbound" }))); } } write_atomic(&ks_file(), &Value::Object(o).to_string())?; }
        clean(&p); let mut l = guard::own(); for x in strings(fw.a("ksApps")) { if Path::new(&x).exists() && !l.iter().any(|y| y.eq_ignore_ascii_case(&x)) { l.push(x); } } let mut r = Ok(()); let mut put = |name: String, what: What, more: &dyn Fn(&INetFwRule) -> windows::core::Result<()>| if r.is_ok() { r = add(&p, &format!("V2Link Kill Switch · Allow {name}"), &kg, &Want { inbound: false, what }, false, more); };
        for a in &l { put(file_name(a).into(), What::App(a.clone(), String::new()), &|_| Ok(())); } let b = |s: &str| BSTR::from(s); put("TUN".into(), What::No, &|r| unsafe { r.SetLocalAddresses(&b("172.19.0.1,fdfe:dcba:9876::1")) }); if fw.b("ksLan") { put("LAN".into(), What::Ips("LocalSubnet,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,169.254.0.0/16,fe80::/10,fc00::/7,224.0.0.0/4,255.255.255.255".into()), &|_| Ok(())); }
        put("DHCP".into(), What::No, &|r| unsafe { r.SetProtocol(17)?; r.SetRemotePorts(&b("67,547")) }); if fw.b("ksDns") { put("DNS".into(), What::No, &|r| unsafe { r.SetProtocol(17)?; r.SetRemotePorts(&b("53")) }); } if r.is_err() { let _ = std::fs::remove_file(ks_file()); return r; }
        if guard::only().is_some() { return Ok(()); } // a test: everything but the last step
        for (_, bit) in PROFILES { unsafe { p.put_DefaultOutboundAction(NET_FW_PROFILE_TYPE2(bit), NET_FW_ACTION_BLOCK).map_err(e)?; } } log("Kill switch on"); Ok(())
    })
}
/// takes away everything V2Link added
pub fn remove_all() -> Res<()> { kill_switch(false, &Value::Null)?; let g = group(); let mut n: HashMap<String, usize> = HashMap::new(); for h in all().into_iter().filter(|h| h.group == g) { *n.entry(h.name).or_default() += 1; } if n.is_empty() { return Ok(()); } com(|| { let p = policy()?; for (x, t) in &n { remove(&p, x, t + 1); } Ok(()) }) }
