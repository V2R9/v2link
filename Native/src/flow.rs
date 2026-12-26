//! Connecting, changing things while connected, and ending it. All of this runs on worker threads: `with` touches the program's
//! state for a moment, everything that waits happens in between.
use crate::app::{with, App};
use crate::engine::sys::{go, log, nap};
use crate::engine::timer::{cancel, later};
use crate::engine::{core, dns, http, tls};
use crate::logic::common::*;
use crate::logic::config::{self, Opts};
use crate::logic::json::*;
use crate::logic::parser::{self, Res};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::Duration;

/// changes that don’t concern the engine
const QUIET: [&str; 19] = ["failover", "accent", "motion", "hideIp", "autoUnknown", "speedV2", "autoConnect", "autoUpdate", "closeToTray", "minimizeToTray", "keepWarm", "theme", "monitorEvery", "hotkey", "browserHost", "autoCheckUpdate", "lang", "autoBy", "autoEvery"];
pub fn matters(patch: &Value) -> bool { patch.as_object().map_or(false, |m| m.keys().any(|k| !QUIET.contains(&k.as_str()))) }

/// the servers behind a choice: Auto has many, "No VPN" none
pub fn pool_of(p: &Value) -> Vec<Value> { if p.b("auto") { p.a("pool").to_vec() } else if p.b("none") { vec![] } else { vec![p.clone()] } }

// ---------- the big button ----------
pub fn click(a: &mut App) { if a.rt.paused_until > 0 { return resume(a); } if a.rt.connected { go(|| disconnect(false)); } else if a.needs_server() { a.open_add(); } else { connect_click(a); } }
/// asks what has to be asked, then connects
pub fn connect_click(a: &mut App) {
    if a.rt.busy { return; } if a.active().is_none() { a.toast("Add a server first", 0); a.go("servers"); return; }
    if a.rt.ready && a.rt.info.xray.is_none() { return a.confirm("The engine is missing", "V2Link needs Xray to connect. Download it from GitHub now (about 15 MB)?", "Download", false, |a| a.download("all")); }
    if a.s().s("mode") == "tun" { if !a.rt.info.admin { return a.confirm("Whole PC mode needs administrator rights", "V2Link restarts as administrator and connects again by itself.", "Restart", false, |a| a.elevate(true)); } if a.rt.ready && !a.rt.info.wintun { return a.confirm("Wintun driver is missing", "Whole PC mode needs wintun.dll (from wintun.net, about 400 KB). Download it now?", "Download", false, |a| a.download("wintun")); } }
    go(connect);
}
pub fn connect() {
    let Some(p) = with(|a| { if a.rt.busy { return None; } let p = a.active()?; a.rt.busy = true; a.rt.stand_in = None; a.rt.alert.clear(); Some(p) }) else { return }; let r = try_connect(&p);
    let ok = with(|a| { a.rt.busy = false; match &r {
        Ok((since, pid)) => { let m = a.s().s("mode").to_string(); let r = &mut a.rt; r.connected = true; r.since = *since; r.mode = m; r.pid = *pid; r.ip.clear(); r.loc.clear(); r.ping = None; r.last = None; r.hist.clear(); r.paused_until = 0; a.st.put("wasConnected", true); a.save(); true }
        Err(e) => { a.rt.connected = false; a.alert(e); false } } }); crate::tray::update();
    if ok { go(find_server_ips); let id = p.s("id").to_string(); later("after-connect", 700, move || after_connect(&id)); if with(|a| a.st.b("firewall.killSwitch")) { crate::app::kill_switch(true); } }
}
fn try_connect(p: &Value) -> Res<(i64, u32)> {
    if p.b("auto") && p.a("pool").is_empty() { return Err("No servers to choose from. Add servers, or pick another group for Auto.".into()); } if is_notice(p) { return Err(format!("“{}” is a message from your provider, not a server. Choose another server, or Auto · Best server.", p.s("name"))); }
    for m in pool_of(p) { refresh_dynamic(&m); } let p = with(|a| a.active()).unwrap_or(p.clone()); prepare(&p);
    let more: Vec<Value> = with(|a| a.udp_profiles()).into_iter().filter(|x| !pool_of(&p).iter().any(|m| m.s("id") == x.s("id"))).collect(); if !more.is_empty() { prepare(&json!({ "auto": true, "pool": more })); } start_core(&p)
}
pub fn prepare(p: &Value) { std::thread::scope(|s| { s.spawn(|| resolve_hosts(p)); s.spawn(|| fetch_pins(p)); }); }
pub fn disconnect(keep: bool) {
    if !with(|a| !std::mem::replace(&mut a.rt.busy, true)) { return; } core::stop();
    with(|a| { let r = &mut a.rt; r.busy = false; r.connected = false; r.since = 0; r.ip.clear(); r.loc.clear(); r.ping = None; r.pid = 0; r.up = 0.0; r.down = 0.0; r.run_cfg = None; if !keep { a.st.put("wasConnected", false); a.save(); } }); crate::tray::update(); if !keep { crate::boost::rest(); }
}

// ---------- starting the engine ----------
fn start_core(p: &Value) -> Res<(i64, u32)> {
    crate::boost::prepare(); let q = with(|a| { let q = a.running(p); a.rt.run_key = a.rt.road_key.clone(); a.rt.run_cfg = None; a.rt.names.clear(); a.rt.gen = 1; q }); let dead = names_dead(&q); with(|a| { a.rt.dns_vpn = if dead { "yes".into() } else { String::new() }; a.rt.dns_vpn_key = a.dns_key(); });
    let (cfg, mode, ports) = with(|a| -> Res<_> { let c = start_args(a, &q)?; let s = a.s(); Ok((c, s.s("mode").to_string(), [s.i("socksPort"), s.i("httpPort"), s.i("metricsPort")])) })?;
    let r = core::start(&serde_json::to_string_pretty(&cfg).unwrap(), &mode, ports, config::BYPASS)?; with(|a| { a.rt.run_cfg = Some(cfg); a.rt.run_dns = a.dns_key(); a.rt.run_id = q.s("id").into(); }); Ok(r)
}
/// the configuration for this server, and what belongs to this connection
pub fn start_args(a: &mut App, p: &Value) -> Res<Value> {
    a.rt.udp_pool = if a.s().s("udpServer") == "auto" { a.udp_profiles() } else { vec![] }; a.rt.conn_pool = p.b("auto").then(|| p.a("pool").to_vec()); let c = config::build(&a.st, p, &a.options())?;
    a.rt.auto_names = p.b("auto").then(|| p.a("pool").iter().map(|m| m.s("name").to_string()).collect()); a.rt.auto_now = None; a.rt.auto_pick = None; a.rt.voice_pick = None; a.rt.bench_at = 0; Ok(c)
}
/// Whole PC mode with name lookups outside the VPN: does anybody answer there? Many networks swallow these questions, and then nothing
/// would open although the VPN works. Tried before the start; without an answer they go through the VPN from the beginning.
fn names_dead(p: &Value) -> bool {
    let Some((net, l)) = with(|a| { let s = a.s(); if s.s("mode") != "tun" || s.at("dnsViaVpn") != &Value::Bool(false) || p.b("none") { return None; } let net = a.main_link(); let k = a.st.at("namesDead"); if k.b("net") && k.s("net") == net && now() - k.i("at") < 3 * 86_400_000 { return Some((net, None)); } Some((net, Some(config::dns_addrs(s, s.s("dnsRemote"), true).into_iter().filter(|x| ip4(x).is_some()).collect::<Vec<_>>()))) }) else { return false };
    let Some(l) = l else { return true }; if l.is_empty() { return false; } let r = dns::test(l.iter().map(|x| dns::Ask { id: x.clone(), addr: x.clone(), card: true, vpn: false }).collect(), &odd_name(), 1800, 0);
    let dead = l.iter().all(|x| r.get(x).map_or(true, |r| r.error.as_deref() == Some("No answer"))); if dead { with(|a| { a.st.put("namesDead", json!({ "net": net, "at": now() })); a.save(); }); } dead
}
/// a name nobody has asked for before, so nobody can answer from memory
pub fn odd_name() -> String { format!("v{:07x}.example.com", rnd() as u32 & 0xfff_ffff) }

// ---------- changes that don’t cut the connection ----------
static LIVE: Mutex<()> = Mutex::new(()); // one after the other: two at the same moment would number their ways alike
/// Rules, block lists, another server, another way to it: the running engine takes them over. What is open goes on where it is, new
/// connections follow the new settings at once. Only the mode, ports, DNS and Auto's group need a new start (then: false, and why).
pub fn apply_live(p: &Value, force: &[&str]) -> bool { let _g = LIVE.lock().unwrap_or_else(|e| e.into_inner()); match apply_now(p, force) { Ok(()) => true, Err(why) => { with(|a| a.rt.why = why); false } } }
fn apply_now(p: &Value, force: &[&str]) -> Res<()> {
    let (q, other, look) = with(|a| -> Res<_> {
        let Some(c) = &a.rt.run_cfg else { return Err("it is still starting".into()) }; if a.rt.run_dns != a.dns_key() { return Err("the DNS settings changed".into()); } let mut q = a.running(p); let other = q.s("id") != a.rt.run_id; if q.b("auto") != a.rt.conn_pool.is_some() { return Err("Auto was turned on or off".into()); }
        let named = a.s().a("rules").iter().any(|r| r.at("enabled") != &Value::Bool(false) && r.s("action") == "proxy" && r.b("serverId") && !c.a("outbounds").iter().any(|o| o.s("tag").strip_prefix("srv-") == Some(r.s("serverId")))); if let Some(l) = &a.rt.conn_pool { if q.b("auto") { q.put("pool", l.clone()); } } Ok((q, other, named || other))
    })?;
    if other { for m in pool_of(&q) { refresh_dynamic(&m); } } let q = if other { with(|a| if q.b("auto") { q.clone() } else { a.running(p) }) } else { q }; if look { prepare(&q); }
    let force: Vec<String> = force.iter().map(|x| x.to_string()).collect(); let mut k = 0;
    let (next, plan) = loop {
        let (next, plan, api) = with(|a| -> Res<_> { let next = config::build(&a.st, &q, &a.options())?; let r = &a.rt; let Some(old) = &r.run_cfg else { return Err("it is still starting".into()) }; let Some(plan) = config::live_plan(old, &next, &r.names, r.gen + 1, &force) else { let l: Vec<&str> = next.as_object().unwrap().iter().filter(|(k, v)| old.get(k.as_str()) != Some(v)).map(|(k, _)| k.as_str()).collect(); return Err(format!("changed: {}", l.join(", "))) }; Ok((next, plan, a.api_port())) })?;
        if plan.same { break (next, plan); } with(|a| a.rt.gen += 1); // also after a failed try: half of it may have arrived
        match core::reroute(api, &plan.routing, &plan.add, plan.remove.clone()) { Ok(()) => break (next, plan), Err(e) => { let l = e.to_lowercase(); if k >= 2 || !with(|a| a.rt.connected) || !["dial", "deadline", "did not answer", "existing tag"].iter().any(|x| l.contains(x)) { return Err(e); } k += 1; nap(2500); } } // the PC is busy: a moment later is better than cutting everything
    };
    let picks = with(|a| { let r = &mut a.rt; if !plan.same { r.names = plan.names.clone(); } r.run_cfg = Some(next); r.run_key = r.road_key.clone(); r.run_id = q.s("id").into(); (r.auto_pick.clone(), r.voice_pick.clone(), a.api_port()) });
    // new rules come with new groups, which don’t know the servers V2Link had picked
    if !plan.same { for b in plan.routing.a("balancers") { let t = b.s("tag"); if let (Some(p), "best" | "s.best") = (&picks.0, t) { let _ = core::balancer(picks.2, t, &format!("{}{p}", if t == "s.best" { "s." } else { "" })); } } if let Some(v) = &picks.1 { let _ = core::balancer(picks.2, "voice", v); } go(find_server_ips); }
    if other { with(|a| { let r = &mut a.rt; r.ip.clear(); r.loc.clear(); r.ping = None; }); crate::tray::update(); go(|| { test(true); }); } Ok(())
}
/// live when possible, with a new start otherwise
fn renew(p: &Value) -> Res<()> { if apply_live(p, &[]) { return Ok(()); } let why = with(|a| a.rt.why.clone()); log(format!("The engine has to start again ({why})")); let (since, pid) = start_core(p)?; with(|a| { a.rt.since = since; a.rt.pid = pid; }); Ok(()) }
pub fn reconnect_soon(a: &App) { if a.rt.connected { later("reconnect", 500, || { let Some(p) = with(|a| if a.rt.connected && !a.rt.busy { a.active() } else { None }) else { return }; if !apply_live(&p, &[]) { let why = with(|a| a.rt.why.clone()); start_again(&p, &why); } }); } }
/// a new engine in place of the running one. This ends every open connection, so it is the last resort, and the reason goes into the log
pub fn start_again(p: &Value, why: &str) -> bool {
    if !with(|a| if !a.rt.connected || a.rt.busy { false } else { a.rt.busy = true; true }) { return false; } log(format!("The engine has to start again ({})", why.chars().take(160).collect::<String>())); let r = start_core(p);
    let ok = with(|a| { a.rt.busy = false; match r { Ok((since, pid)) => { let m = a.s().s("mode").to_string(); a.rt.since = since; a.rt.pid = pid; a.rt.mode = m; a.rt.alert.clear(); true } Err(e) => { a.rt.connected = false; a.alert(&e); false } } }); crate::tray::update(); if ok { go(find_server_ips); } ok
}
/// Whole PC mode without its virtual network card: programs are online past the VPN, or not at all. A few tries, then it is said plainly.
pub fn card_lost() {
    let Some((p, busy, tries)) = with(|a| { if !a.rt.connected { return None; } let t = now(); a.rt.card_tries.retain(|x| t - x < 300_000); Some((a.active()?, a.rt.busy, a.rt.card_tries.len())) }) else { return }; if busy { nap(3000); return card_lost(); }
    if tries < 4 { with(|a| a.rt.card_tries.push(now())); start_again(&p, "the virtual network card was gone"); return; }
    disconnect(true); with(|a| a.alert("Whole PC mode loses its virtual network card again and again. Restart the PC, or use System Proxy for now.")); crate::tray::notify("V2Link disconnected", "Whole PC mode does not work right now. Open V2Link for details.", true);
}

// ---------- where the servers are ----------
/// Every server name is looked up now, so the engine never has to ask Windows while connected (and can’t loop into its own tunnel). What was
/// found is remembered: a server hardly ever moves, and on a bad line asking again could take longer than connecting.
fn resolve_hosts(p: &Value) {
    let l: Vec<(String, bool)> = with(|a| { let t = now(); let mut l = vec![]; for h in config::server_hosts(&a.st, p) { let k = a.st.at("hostIps").get(&h).cloned().unwrap_or(Value::Null); if k.b("0") && t - k.i("1") < 12 * 3_600_000 { a.rt.host_ips.insert(h.clone(), k.s("0").into()); if t - k.i("1") > 30 * 60_000 { l.push((h, true)); } } else { l.push((h, false)); } } l });
    std::thread::scope(|s| for (h, later) in l { if later { go(move || look_up(&h)); } else { s.spawn(move || look_up(&h)); } });
}
fn good(l: &[String]) -> Option<String> { let l: Vec<&String> = l.iter().filter(|x| !["10.", "127.", "0.", "192.168."].iter().any(|p| x.starts_with(p))).collect(); l.iter().find(|x| !x.contains(':')).or(l.first()).map(|x| x.to_string()) }
/// Windows first; when it hesitates or its answer is a fake one, public servers too (the network's own DNS may hide the server)
fn look_up(h: &str) {
    let (t, r) = channel(); { let (t, h) = (t.clone(), h.to_string()); go(move || { let _ = t.send(dns::resolve(&h, 15_000).and_then(|l| good(&l))); }); } let mut ip = match r.recv_timeout(Duration::from_millis(1200)) { Ok(x) => x, Err(_) => None };
    if ip.is_none() { let h2 = h.to_string(); go(move || { let a = |id: &str, x: &str| dns::Ask { id: id.into(), addr: x.into(), ..Default::default() }; let m = dns::test(vec![a("a", "https://1.1.1.1/dns-query"), a("b", "8.8.8.8")], &h2, 4000, 0); let l: Vec<String> = ["a", "b"].iter().filter_map(|k| m.get(*k)).filter(|x| !x.fake).flat_map(|x| x.ips.clone()).collect(); let _ = t.send(good(&l)); }); for _ in 0..2 { match r.recv_timeout(Duration::from_secs(9)) { Ok(Some(x)) => { ip = Some(x); break; } Ok(None) => {} Err(_) => break } } }
    if let Some(ip) = ip { with(|a| { a.rt.host_ips.insert(h.into(), ip.clone()); let m = a.st.slot("hostIps"); if !m.is_object() { *m = json!({}); } m.as_object_mut().unwrap().insert(h.into(), json!([ip, now()])); a.save(); }); }
}
/// the server doesn’t answer where it was: look its address up again next time
pub fn forget_hosts(a: &mut App, p: &Value) { for h in config::server_hosts(&a.st, p) { if let Some(m) = a.st.slot("hostIps").as_object_mut() { m.shift_remove(&h); } } }
/// Servers with a certificate of their own making: the one they show now is remembered, and only that one is accepted
fn fetch_pins(p: &Value) {
    let keys: HashSet<String> = with(|a| { let mut l: Vec<Value> = pool_of(p).iter().map(|m| m.at("outbound").clone()).collect(); for r in a.s().a("rules") { if r.at("enabled") != &Value::Bool(false) && r.s("action") == "proxy" { if let Some(x) = a.profile(r.s("serverId")) { l.push(x.at("outbound").clone()); } } } l.iter().filter_map(config::pin_key).collect() });
    std::thread::scope(|s| for k in keys { s.spawn(move || { let v: Vec<&str> = k.split('|').collect(); let r = tls::cert_hash(v[0], v[1].parse().unwrap_or(443), v[2]); with(|a| match &r { Ok(h) => { a.rt.pins.insert(k.clone(), h.clone()); } Err(_) => { a.rt.pins.remove(&k); } }); }); });
}
/// an Outline key that can change: what is it today?
fn refresh_dynamic(p: &Value) {
    let u = p.s("dynamicUrl"); if u.is_empty() { return; } let Ok(r) = http::get(u, 0, 25_000) else { return }; let Ok(f) = parser::outline_dynamic(&r.text(), p.s("name")) else { return };
    with(|a| { let id = p.s("id").to_string(); if let Some(x) = a.st.list("profiles").iter_mut().find(|x| x.s("id") == id) { for k in ["outbound", "address", "port"] { x.put(k, f.at(k).clone()); } } a.save(); });
}
fn find_server_ips() { let l: Vec<String> = with(|a| { let Some(p) = a.active() else { return vec![] }; let mut l: Vec<String> = pool_of(&p).iter().map(|m| m.s("address").to_string()).collect(); for r in a.s().a("rules") { if let Some(x) = a.profile(r.s("serverId")) { l.push(x.s("address").into()); } } l }); let mut set = HashSet::new(); for h in l { if is_ip(&h) { set.insert(h); } else if !h.is_empty() { set.extend(dns::resolve(&h, 8000).unwrap_or_default()); } } with(|a| a.rt.server_ips = set); }

// ---------- is it working? ----------
/// Cloudflare's page that says who is asking: proves that the way works, and shows where it comes out
pub fn trace(port: i64) -> Res<(HashMap<String, String>, i64)> {
    let t = std::time::Instant::now(); let r = http::get("https://www.cloudflare.com/cdn-cgi/trace", port, 10_000).map_err(|e| if port == 0 { e } else if e.contains("too long") { "The server took too long to answer.".into() } else { "The server did not answer. It may be offline or blocked on your network, or its settings are out of date: try another server, or update the subscription.".to_string() })?;
    Ok((r.text().lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.trim().to_string())).collect(), t.elapsed().as_millis() as i64))
}
/// how long a packet takes through the VPN and back: small questions on one open connection (the first one, with everything it has to set up, takes several times as long)
fn real_ping(port: i64) -> Option<i64> { use crate::engine::pipe::{Pipe, Run, Way}; let (mut p, _) = Pipe::hello(&std::sync::Arc::new(Run::default()), Way::Http(port as u16), 8000).ok()?; (0..4).filter_map(|_| p.ping(4000).ok()).map(|x| x.round() as i64).min() }
/// first: what to show when it can’t be measured
fn see_ping(port: i64, first: Option<i64>) { if let Some(ms) = real_ping(port).or(first) { with(|a| if a.rt.connected { a.rt.ping = Some(ms); }); crate::tray::update(); } }
pub fn test(quiet: bool) -> bool {
    if !with(|a| a.rt.connected && !std::mem::replace(&mut a.rt.testing, true)) { return false; } let port = with(|a| a.probe_ports().0); let r = trace(port); if let Ok((_, ms)) = &r { let ms = *ms; go(move || see_ping(port, Some(ms))); }
    with(|a| {
        a.rt.testing = false; if !a.rt.connected { return false; }
        match r {
            Ok((m, _)) => { let ip = m.get("ip").cloned().unwrap_or_default(); let loc = m.get("loc").cloned().unwrap_or_default(); let ok = !ip.is_empty(); a.rt.ip = ip; if a.rt.ping == Some(-1) { a.rt.ping = None; } if let Some(u) = a.active().map(|p| a.running(&p)) { if !loc.is_empty() && !u.b("auto") { let id = u.s("id").to_string(); if !a.st.at("exits").is_object() { a.st.put("exits", json!({})); } a.st.slot("exits").as_object_mut().unwrap().insert(id, loc.clone().into()); a.save(); } } if ok { a.toast(&format!("Connected · {}", region(&loc)), 1); } a.rt.loc = loc; ok }
            Err(e) => { a.rt.ip.clear(); a.rt.ping = Some(-1); if !quiet { a.toast(&format!("Connection test failed: {e}"), 2); } false }
        }
    })
}
/// After connecting: does it work? If not, and Mux is on, once more without Mux; what helps is remembered for this server.
fn after_connect(id: &str) {
    let Some((p, mux)) = with(|a| { let p = a.active()?; if p.s("id") != id { return None; } let m = !p.b("auto") && !p.b("none") && config::mux_active(a.s(), &p); Some((p, m)) }) else { return }; let ok = test(mux); if !ok { with(|a| forget_hosts(a, &p)); }
    if !ok && mux && with(|a| a.rt.connected && a.st.s("activeId") == id) {
        let set = |v: bool| with(|a| { if let Some(x) = a.st.list("profiles").iter_mut().find(|x| x.s("id") == id) { x.put("noMux", v); } a.save(); a.active() }); let Some(q) = set(true) else { return };
        match renew(&q) { Ok(()) => { nap(700); if test(true) { with(|a| a.toast("This server does not support Mux, so it is off for this server now", 1)); } else { set(false); with(|a| a.toast("The server is not answering", 2)); } } Err(e) => { set(false); with(|a| a.alert(&e)); } }
    }
    warm(true);
}
/// A tiny request now and then keeps the connection to the server open, so the next page doesn’t pay for a new handshake.
pub fn warm(all: bool) {
    const U: [&str; 3] = ["https://www.google.com/generate_204", "https://www.gstatic.com/generate_204", "https://cp.cloudflare.com/generate_204"]; static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0); let Some(port) = with(|a| (a.rt.connected && !a.rt.busy && a.s().at("keepWarm") != &Value::Bool(false)).then(|| a.probe_ports().0)) else { return };
    if !all && crate::win::shown() && with(|a| a.page == "home") { return see_ping(port, None); } let l: Vec<&str> = if all { U.to_vec() } else { vec![U[N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 3]] }; std::thread::scope(|s| for u in l { s.spawn(move || { let _ = http::ask(u, http::Ask { proxy: port, ms: 25_000, ..Default::default() }); }); });
}

// ---------- a break ----------
pub fn pause(min: i64) { disconnect(true); with(|a| a.rt.paused_until = now() + min * 60_000); later("pause", min as u64 * 60_000, || with(resume)); }
pub fn resume(a: &mut App) { cancel("pause"); a.rt.paused_until = 0; if !a.rt.connected { go(connect); } }

// ---------- the counters ----------
#[derive(Default, Clone, Copy)] pub struct Sum { pub up: f64, pub down: f64, pub vpn_up: f64, pub vpn_down: f64, pub direct_up: f64, pub direct_down: f64 }
/// "proxy~3" is the third server of this session
pub fn plain(k: &str) -> &str { match k.rsplit_once('~') { Some((a, n)) if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => a, _ => k } }
fn is_vpn(k: &str) -> bool { k == "proxy" || ["s.", "srv-", "auto-", "udp-"].iter().any(|p| k.starts_with(p)) }
pub fn poll() {
    let Some(st) = core::stats() else { return }; let sum = |g: &str, f: &dyn Fn(&str) -> bool, k: &str| st.at(g).as_object().map_or(0.0, |m| m.iter().filter(|(n, _)| f(plain(n))).map(|(_, v)| v.f(k)).sum()); let inb = |k: &str| k != "api" && k != "metrics"; let dir = |k: &str| k == "direct";
    let c = Sum { up: sum("inbound", &inb, "uplink"), down: sum("inbound", &inb, "downlink"), vpn_up: sum("outbound", &is_vpn, "uplink"), vpn_down: sum("outbound", &is_vpn, "downlink"), direct_up: sum("outbound", &dir, "uplink"), direct_down: sum("outbound", &dir, "downlink") };
    with(|a| {
        if !a.rt.connected { return; } let r = &mut a.rt; let t = std::time::Instant::now(); let mut steps = 1; if let Some((l, at)) = &r.last { if c.up >= l.up { let dt = t.duration_since(*at).as_secs_f64().max(0.05); steps = (dt.round() as usize).clamp(1, 90); r.up = ((c.up - l.up) / dt).max(0.0); r.down = ((c.down - l.down) / dt).max(0.0); } }
        r.last = Some((c, t)); r.sum = c; for _ in 0..steps { r.hist.push([Some(r.down as f32), Some(r.up as f32)]); } let n = r.hist.len(); if n > 92 { r.hist.drain(..n - 92); }
        if let (Some(names), None) = (&r.auto_names, &r.auto_pick) { let best = st.at("observatory").as_object().and_then(|m| m.values().filter(|o| o.b("alive")).filter_map(|o| Some((o.s("outbound_tag").strip_prefix("auto-")?.parse::<usize>().ok()?, o.i("delay")))).min_by_key(|x| x.1)); r.auto_now = best.map(|(i, d)| (names.get(i).cloned().unwrap_or_default(), format!("{d} ms"))); }
    });
}
/// Subscriptions often carry messages disguised as servers (address 127.0.0.1): "days left", "update your app"…
pub fn is_notice(p: &Value) -> bool { if p.b("auto") || p.b("none") { return false; } let a = p.s("address").trim().to_lowercase(); a.starts_with("127.") || a == "0.0.0.0" || a == "localhost" || a == "::1" || a == "::" }
/// servers that talk UDP can’t be measured with a TCP ping
pub fn is_udp(p: &Value) -> bool { ["hysteria", "wireguard"].contains(&p.s("outbound.protocol")) || p.s("outbound.streamSettings.network") == "kcp" }
#[allow(dead_code)] fn _opts(_: Opts) {}
