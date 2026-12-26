//! App approval: which programs may use the internet.
//!   off     nothing is asked (decisions about single programs still count)
//!   notify  nothing is blocked, but you hear about every program that goes online for the first time
//!   ask     every program is blocked until you allow it, and V2Link asks
//!   lock    the same without asking: only allowed programs work
//! Per program: allow, block, vpn (only while it goes through the VPN).
use super::sys::*;
use super::wfp::{Rule as F, Stopped, Wfp, C};
use super::{geoip, names, netstat, programs, signed, timer};
use crate::logic::common::now;
use crate::logic::json::*;
use crate::logic::parser::Res;
use crate::logic::text::file_name;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Mutex;

#[derive(Clone, Default)] pub struct Rule { pub key: String, pub name: String, pub action: String, pub signer: Option<String>, /** the same program in more than one folder (after updates) */ pub paths: Vec<String>, pub until: i64, pub at: i64 }
#[allow(dead_code)] impl Rule { pub fn path(&self) -> &str { self.paths.last().map_or("", |s| s.as_str()) } fn over(&self) -> bool { self.until > 0 && self.until < now() } pub fn missing(&self) -> bool { !self.paths.iter().any(|p| p.eq_ignore_ascii_case("System") || Path::new(p).exists()) } }
#[derive(Clone, Default)] pub struct Dest { pub ip: String, pub port: u16, pub proto: String, pub cc: String, pub host: String, pub n: usize }
#[derive(Clone, Default)] pub struct Wait { pub key: String, pub path: String, pub name: String, /** only a report: it is online already */ pub new: bool, pub count: usize, pub last: i64, pub muted: i64, pub dests: Vec<Dest> }
#[derive(Clone, Default)] pub struct Seen { pub t: i64, pub path: String, pub name: String, pub to: Dest, pub why: &'static str, pub inbound: bool, pub n: usize }
/// what the window shows
#[derive(Clone, Default)] pub struct View { pub mode: String, pub lan: bool, pub dns: bool, pub windows: bool, pub popup: bool, pub active: bool, pub error: String, pub blocked: u64, pub rules: Vec<Rule>, pub waiting: Vec<Wait> }
#[derive(Default)] struct St { mode: String, lan: bool, dns: bool, windows: bool, popup: bool, ports: Vec<u16>, tun: Vec<String>, rules: Vec<Rule>, waiting: Vec<Wait>, known: HashSet<String>, ready: bool, holders: HashMap<&'static str, Vec<String>>, held: Vec<String>, recent: VecDeque<Seen>, active: bool, error: String, blocked: u64 }
static G: Mutex<Option<St>> = Mutex::new(None);
static W: Mutex<Option<Wfp>> = Mutex::new(None);
fn with<T>(f: impl FnOnce(&mut St) -> T) -> T { let mut g = G.lock().unwrap_or_else(|e| e.into_inner()); f(g.get_or_insert_with(|| St { mode: "off".into(), lan: true, dns: true, windows: true, popup: true, ports: vec![10808, 10809], tun: vec!["172.19.0.1".into(), "fdfe:dcba:9876::1".into()], ..Default::default() })) }
impl St { fn strict(&self) -> bool { self.mode == "ask" || self.mode == "lock" } fn needs(&self) -> bool { self.strict() || !self.held.is_empty() || self.rules.iter().any(|r| !r.over() && r.action != "allow") } fn rule(&mut self, k: &str) -> Option<&mut Rule> { self.rules.iter_mut().find(|r| r.key == k) } }
fn file() -> std::path::PathBuf { paths().data.join("guard.json") }
fn bump() { timer::later("guard-news", 400, crate::app::guard_news); }

pub fn init() {
    let v: Value = std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()).unwrap_or(Value::Null);
    if v.is_object() { with(|s| { s.mode = first(&[v.s("mode"), "off"]); let on = |k: &str| v.get(k).map_or(true, truthy); s.lan = on("lan"); s.dns = on("dns"); s.windows = on("windows"); s.popup = on("popup"); let p: Vec<u16> = v.a("ports").iter().filter_map(number).map(|n| n as u16).filter(|n| *n > 0).collect(); if !p.is_empty() { s.ports = p; } for r in v.a("rules") { let r = Rule { key: r.s("key").into(), name: r.s("name").into(), action: first(&[r.s("action"), "allow"]), signer: r.at("signer").as_str().map(String::from), paths: strings(r.a("paths")), until: r.i("until"), at: r.i("at") }; if !r.key.is_empty() && !r.paths.is_empty() && !r.over() { s.rules.push(r); } } s.known = strings(v.a("known")).into_iter().collect(); s.ready = !s.known.is_empty(); }); }
    if with(|s| s.needs()) && is_admin() { go(quiet_apply); } timer::every("guard", 3000, || { tick(); 4000 });
}
fn save() { let v = with(|s| json!({ "mode": s.mode, "lan": s.lan, "dns": s.dns, "windows": s.windows, "popup": s.popup, "ports": s.ports, "rules": s.rules.iter().map(|r| json!({ "key": r.key, "name": r.name, "action": r.action, "signer": r.signer, "paths": r.paths, "until": r.until, "at": r.at })).collect::<Vec<_>>(), "known": s.known })); if let Err(e) = write_atomic(&file(), &v.to_string()) { log(format!("[Guard.save] {e}")); } }
/// mode, lan, dns, windows, popup, ports, tun: what is not named stays
pub fn set(v: &Value) -> Res<()> {
    let turned = with(|s| { let old = s.mode.clone(); if v.b("mode") { s.mode = v.s("mode").into(); } for (k, f) in [("lan", &mut s.lan as *mut bool), ("dns", &mut s.dns), ("windows", &mut s.windows), ("popup", &mut s.popup)] { if let Some(x) = v.get(k) { unsafe { *f = truthy(x); } } } let p: Vec<u16> = v.a("ports").iter().filter_map(number).map(|n| n as u16).filter(|n| *n > 0).collect(); if !p.is_empty() { s.ports = p; } let t = strings(v.a("tun")); if !t.is_empty() { s.tun = t; } if s.mode != old { s.waiting.clear(); if s.mode == "notify" { s.ready = false; } return Some(s.mode.clone()); } None }); // "Tell me" first learns what is online now and then reports only what is new
    if let Some(m) = turned { log(format!("App approval: {m}")); } save(); let r = apply(); crate::app::guard_news(); r
}
/// allow, block, vpn, forget. minutes 0: for good
pub fn decide(path: &str, action: &str, minutes: i64) -> Res<()> {
    let key = key_of(path); let name = name_of(path); with(|s| { if action == "forget" { s.rules.retain(|r| r.key != key); } else { let also = s.waiting.iter().find(|w| w.key == key).map(|w| w.path.clone()); if s.rule(&key).is_none() { s.rules.push(Rule { key: key.clone(), ..Default::default() }); } let r = s.rule(&key).unwrap(); for p in [Some(path.to_string()), also].into_iter().flatten() { if !r.paths.iter().any(|x| x.eq_ignore_ascii_case(&p)) { r.paths.push(p); } } r.action = action.into(); r.name = name; r.at = now(); r.until = if minutes > 0 { now() + minutes * 60_000 } else { 0 }; } s.waiting.retain(|w| w.key != key); });
    if action != "forget" { let p = path.to_string(); go(move || { let who = signed::of(&p); with(|s| if let Some(r) = s.rule(&key) { r.signer = Some(who); }); save(); bump(); }); } save(); let r = apply(); crate::app::guard_news(); r
}
/// "Not now": it stays blocked, and V2Link doesn’t ask about it for a while
pub fn mute(path: &str, minutes: i64) { let k = key_of(path); with(|s| if let Some(i) = s.waiting.iter().position(|w| w.key == k) { if s.waiting[i].new { s.waiting.remove(i); } else { s.waiting[i].muted = now() + minutes.max(1) * 60_000; } }); crate::app::guard_news(); }
/// programs that are online right now and have no decision yet
pub fn undecided() -> Vec<String> { let mut seen = HashSet::new(); let l: Vec<String> = online().into_iter().map(|x| x.0).filter(|p| seen.insert(p.to_lowercase())).collect(); with(|s| l.into_iter().filter(|p| { let k = key_of(p); !s.rules.iter().any(|r| r.key == k) }).collect()) }
/// allows every program that is online right now: a comfortable start for "Ask me"
pub fn allow_online() -> Res<usize> { let l = undecided(); let n = l.len(); let l: Vec<Rule> = l.into_iter().map(|p| Rule { key: key_of(&p), name: name_of(&p), action: "allow".into(), signer: Some(signed::of(&p)), paths: vec![p], at: now(), until: 0 }).collect(); with(|s| for r in l { s.waiting.retain(|w| w.key != r.key); if s.rule(&r.key).is_none() { s.rules.push(r); } }); save(); let r = apply(); crate::app::guard_news(); r.map(|_| n) }
/// Keeps these programs offline until the list changes. Each part of V2Link that asks for it has its own list; never written to disk
pub fn hold(who: &'static str, l: Vec<String>) -> Res<()> { let changed = with(|s| { s.holders.insert(who, l.into_iter().filter(|p| Path::new(p).exists()).collect()); let mut n: Vec<String> = s.holders.values().flatten().map(|p| p.to_lowercase()).collect(); n.sort(); n.dedup(); if n == s.held { return false; } s.held = n; true }); if changed { apply() } else { Ok(()) } }

// ---------- the filters ----------
const LAN: [&str; 9] = ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "224.0.0.0/4", "255.255.255.255/32", "fe80::/10", "fc00::/7", "ff00::/8"];
fn quiet_apply() { if let Err(e) = apply() { log(format!("[Guard] {e}")); } bump(); }
fn apply() -> Res<()> {
    let mut w = W.lock().unwrap_or_else(|e| e.into_inner()); let r = (|| -> Res<bool> { let (needs, strict) = with(|s| (s.needs(), s.strict())); if !needs { *w = None; return Ok(false); } if !is_admin() { return if strict { Err("App approval needs administrator rights. Use “Restart as administrator”.".into()) } else { Err(String::new()) }; } if w.is_none() { *w = Some(Wfp::start(stopped)?); } w.as_mut().unwrap().replace(&build())?; Ok(true) })();
    with(|s| { s.active = matches!(r, Ok(true)); s.error = match &r { Err(e) => e.clone(), _ => String::new() }; }); match r { Err(e) if !e.is_empty() => Err(e), _ => Ok(()) }
}
/// for tests: "every other program" then only means these, so a test never cuts the PC off
pub fn only() -> Option<Vec<String>> { std::env::var("V2LINK_ONLY").ok().filter(|_| paths().alone).map(|v| v.split('|').map(String::from).collect()) }
fn build() -> Vec<F> {
    let mut l: Vec<F> = vec![]; let only = only(); with(|s| {
        let strict = s.strict(); let ports: Vec<C> = s.ports.iter().map(|p| C::RPort(*p)).collect(); let mut add = |weight: u8, block: bool, tag: &'static str, out: bool, conds: Vec<C>| l.push(F { out, weight, block, tag, conds }); let near = |app: Option<&str>| { let mut v: Vec<C> = app.map(|a| C::App(a.into())).into_iter().collect(); v.push(C::Loop); v.extend(ports.iter().cloned()); v };
        for p in own() { add(15, false, "V2Link", false, vec![C::App(p)]); }
        for r in s.rules.iter().filter(|r| !r.over()) { for p in &r.paths { let app = || C::App(p.clone()); match r.action.as_str() { "allow" => if strict { add(13, false, "allowed", false, vec![app()]); }, "vpn" => { add(14, false, "through the VPN", true, near(Some(p))); for t in &s.tun { add(10, false, "through the VPN", false, vec![app(), C::LIp(t.clone())]); } add(9, true, "vpn", false, vec![app()]); } _ => { if !strict { add(12, true, "block", true, near(Some(p))); } add(9, true, "block", false, vec![app()]); } } } } // a blocked program must not slip out through V2Link's own ports either
        for p in &s.held { add(14, true, "held", true, near(Some(p))); add(14, true, "held", false, vec![C::App(p.clone())]); }
        let mut rest = |weight: u8, out: bool, conds: Vec<C>| match &only { None => add(weight, true, "ask", out, conds), Some(l) => for p in l { let mut c = vec![C::App(p.clone())]; c.extend(conds.iter().cloned()); add(weight, true, "ask", out, c); } }; if strict { rest(12, true, near(None)); rest(0, false, vec![]); }
        add(11, false, "this PC", false, vec![C::Loop]); if !strict { return; }
        if s.windows { for p in of_windows() { add(8, false, "Windows", false, vec![C::App(p)]); } } if s.dns { add(7, false, "DNS", true, vec![C::RPort(53)]); } if s.lan { add(6, false, "home network", false, LAN[..6].iter().map(|n| C::RNet(n)).collect()); add(6, false, "home network", false, LAN[6..].iter().map(|n| C::RNet(n)).collect()); }
        add(5, false, "DHCP", false, vec![C::Proto(17), C::RPort(67), C::RPort(68), C::RPort(547), C::RPort(546)]); add(5, false, "ICMP", false, vec![C::Proto(1), C::Proto(58)]);
    }); l
}
/// V2Link itself and its engines
pub fn own() -> Vec<String> { [paths().exe.clone(), xray(), core_dir().join("xray-test.exe")].iter().filter(|p| p.exists()).map(|p| s(p)).collect() }
fn of_windows() -> Vec<String> { let win = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into()); let mut l = vec!["System".to_string()]; for n in ["svchost.exe", "lsass.exe", "services.exe", "smartscreen.exe"] { let p = format!(r"{win}\System32\{n}"); if Path::new(&p).exists() { l.push(p); } } if let Ok(d) = std::fs::read_dir(std::env::var("ProgramData").unwrap_or_default() + r"\Microsoft\Windows Defender\Platform") { for e in d.flatten() { let p = e.path().join("MsMpEng.exe"); if p.exists() { l.push(s(&p)); } } } l }

// ---------- what was stopped ----------
fn stopped(d: Stopped) {
    let key = key_of(&d.path); let old = with(|s| { s.blocked += 1; s.rule(&key).filter(|r| !r.over() && !r.paths.iter().any(|p| p.eq_ignore_ascii_case(&d.path))).map(|r| (r.action.clone(), r.signer.clone().unwrap_or_default())) });
    if let Some((action, signer)) = old { let who = signed::of(&d.path); if action != "allow" || !who.is_empty() && who == signer { with(|s| if let Some(r) = s.rule(&key) { r.paths.retain(|p| p.eq_ignore_ascii_case("System") || Path::new(p).exists()); r.paths.push(d.path.clone()); }); save(); quiet_apply(); return; } } // the same program in a new folder (it updated itself): the decision goes along, unless somebody else made this one
    let ip = d.ip.map_or(String::new(), |i| i.to_string()); let proxy = d.loopback && with(|s| s.ports.contains(&d.port)); let to = Dest { cc: if proxy { String::new() } else { geoip::of(&ip) }, host: if proxy { "the VPN".into() } else { names::of(&ip) }, ip: if proxy { String::new() } else { ip.clone() }, port: d.port, proto: d.proto, n: 1 }; let t = now(); let name = name_of(&d.path);
    let ask = with(|s| {
        if let Some(i) = s.recent.iter().position(|x| x.path == d.path && x.to.ip == to.ip && x.to.port == d.port && x.inbound == d.inbound) { let mut x = s.recent.remove(i).unwrap(); x.n += 1; x.t = t; s.recent.push_front(x); } else { s.recent.push_front(Seen { t, path: d.path.clone(), name: name.clone(), to: to.clone(), why: d.tag, inbound: d.inbound, n: 1 }); s.recent.truncate(300); } // repeated attempts to one place are one line with a count
        if d.tag != "ask" || d.inbound { return false; } let new = !s.waiting.iter().any(|w| w.key == key); if new { s.waiting.push(Wait { key: key.clone(), path: d.path.clone(), name, ..Default::default() }); } let asking = s.mode == "ask"; let w = s.waiting.iter_mut().find(|w| w.key == key).unwrap(); w.count += 1; w.last = t; w.path = d.path.clone();
        if let Some(x) = w.dests.iter_mut().find(|x| x.ip == to.ip && x.port == to.port) { x.n += 1; if x.host.is_empty() { x.host = to.host; } } else { w.dests.insert(0, to); w.dests.truncate(6); } let ask = asking && (new || w.muted > 0 && w.muted < t); if ask { w.muted = 0; } ask
    }); bump(); if ask { crate::app::guard_asks(); }
}
fn tick() {
    if with(|s| { let n = s.rules.len(); s.rules.retain(|r| !r.over()); n != s.rules.len() }) { save(); quiet_apply(); } if with(|s| s.mode != "notify") { return; }
    let on = online(); let (fresh, start) = with(|s| { let start = !s.ready; let mut fresh = vec![]; for (p, c) in on { let key = key_of(&p); if !s.known.insert(key.clone()) || start || s.rules.iter().any(|r| r.key == key) { continue; } fresh.push((key, p, c)); } s.ready = true; (fresh, start) }); let any = !fresh.is_empty(); // new programs: nothing is blocked, you are only told
    for (key, path, c) in fresh { let ip = c.ra.map_or(String::new(), |a| a.to_string()); let dests = if ip.is_empty() { vec![] } else { vec![Dest { cc: geoip::of(&ip), host: names::of(&ip), ip, port: c.rp, proto: if c.tcp { "TCP".into() } else { "UDP".into() }, n: 1 }] }; let name = name_of(&path); with(|s| s.waiting.push(Wait { key, path, name, new: true, count: 1, last: now(), muted: 0, dests })); } if any || start { save(); } if any { bump(); crate::app::guard_asks(); }
}
/// programs with a connection to the internet or the home network right now
fn online() -> Vec<(String, netstat::Raw)> { let skip: HashSet<String> = own().into_iter().chain(of_windows()).map(|p| p.to_lowercase()).collect(); let ports = with(|s| s.ports.clone()); netstat::snapshot().into_iter().filter_map(|c| { if c.tcp { let a = c.ra?; if c.state == netstat::LISTEN || a.is_loopback() && !ports.contains(&c.rp) { return None; } } else if c.la.is_loopback() { return None; } let p = netstat::path(c.pid); (!p.is_empty() && !skip.contains(&p.to_lowercase())).then_some((p, c)) }).collect() }

// ---------- for the window ----------
pub fn view() -> View { with(|s| { let mut rules: Vec<Rule> = s.rules.iter().filter(|r| !r.over()).cloned().collect(); rules.sort_by_key(|r| std::cmp::Reverse(r.at)); let mut waiting = s.waiting.clone(); waiting.sort_by_key(|w| std::cmp::Reverse(w.last)); for d in waiting.iter_mut().flat_map(|w| w.dests.iter_mut()) { if d.host.is_empty() { d.host = names::later(&d.ip); } } View { mode: s.mode.clone(), lan: s.lan, dns: s.dns, windows: s.windows, popup: s.popup, active: s.active, error: s.error.clone(), blocked: s.blocked, rules, waiting } }) }
pub fn history() -> Vec<Seen> { with(|s| { for x in s.recent.iter_mut() { if x.to.host.is_empty() { x.to.host = names::later(&x.to.ip); } } s.recent.iter().cloned().collect() }) }
pub fn clear_history() { with(|s| { s.recent.clear(); s.waiting.clear(); }); crate::app::guard_news(); }
/// for tests: as if this program had been stopped
pub fn pretend(path: &str) { with(|s| if s.mode == "off" { s.mode = "ask".into(); s.popup = true; }); stopped(Stopped { path: path.into(), proto: "TCP".into(), ip: "140.82.121.4".parse().ok(), port: 443, inbound: false, loopback: false, tag: "ask" }); }
/// no more filters: Windows takes them away with the session
pub fn stop() { timer::cancel("guard"); *W.lock().unwrap_or_else(|e| e.into_inner()) = None; }

/// one name per program, the same before and after an update. (The present V2Link wrote its keys the same way.)
pub fn key_of(path: &str) -> String { let p = path.trim().to_lowercase(); let p = match programs::store(&p) { Some((dir, n, who, rest)) => format!(r"{dir}\{n}_{who}{rest}"), None => p.clone() }; let n = p.split('\\').count(); p.split('\\').enumerate().map(|(i, d)| if i > 0 && i + 1 < n && programs::versioned(d).is_some() { "*" } else { d }).collect::<Vec<_>>().join("\\") }
pub fn name_of(path: &str) -> String { programs::name(path) }
#[allow(dead_code)] fn _f(p: &str) -> &str { file_name(p) }
