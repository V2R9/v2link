//! Keeping the connection alive without cutting it.
//! Every few seconds: does something still come in through the VPN? Only when it falls silent, and a question of our own stays without an
//! answer too, the servers themselves are asked, by a separate engine. Then it is known what is wrong:
//!   the server answers there: only our connections to it are stuck; new ones are opened, whatever still works goes on
//!   it doesn’t, another does: that one stands in until the chosen server is back
//!   nobody answers:           the internet itself is down; nothing is touched, it comes back by itself
//! The engine is never started again for this: that would end every download, call and answer that is still on its way.
use crate::app::{look, with, App};
use crate::engine::bench::Crowd;
use crate::engine::sys::log;
use crate::engine::{core, dns, nettools, timer};
use crate::flow::{self, is_notice};
use crate::logic::common::now;
use crate::logic::config::mux_active;
use crate::logic::json::*;
use crate::{measure, tray, win};
use std::sync::Mutex;

#[derive(Default)] struct W { got: f64, sent: f64, heard: i64, asked: i64, last: i64, wait: i64, back_at: i64, good: u32, names_at: i64, no_names: u32, told: String }
static S: Mutex<Option<W>> = Mutex::new(None);
fn w<T>(f: impl FnOnce(&mut W) -> T) -> T { f(S.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| W { wait: 45_000, ..Default::default() })) }
pub fn start() { timer::every("watch", 3000, || { tunnel(); look_back(); 2500 }); timer::every("watch-names", 4000, || { names(); 2500 }); timer::every("auto", 20_000, || { measure::auto_tick(); 20_000 }); }
fn free(a: &App) -> bool { a.rt.connected && !a.rt.busy && !a.rt.bench.running && !a.rt.tuning }

/// Do these servers answer? Asked through an engine of their own, so nothing that is stuck here gets in the way
fn ask(l: &[Value]) -> Option<Map<String, Value>> {
    if with(|a| { let b = &mut a.rt.bench; if b.running || a.rt.tuning { return true; } b.running = true; b.busy.clear(); b.live.clear(); b.part = 0.5; b.step = "Checking whether your servers answer…".into(); false }) { return None; }
    let res = Mutex::new(Map::new()); let r = measure::with_engine(l, &res, |run, ok| { let c = Crowd::new(ok.to_vec(), run); c.run(&[], 0); for x in c.now().servers { res.lock().unwrap().insert(x.0, Value::Object(x.3)); } }); with(|a| a.rt.bench.running = false); if let Err(e) = r { log(format!("[Watch] {e}")); return None; } Some(res.into_inner().unwrap())
}
/// many streams inside a few connections: when one of those gets stuck, everything new lands in it too
fn shares(a: &App, p: &Value) -> bool { ["xhttp", "splithttp", "grpc", "http", "h2", "kcp"].contains(&p.s("outbound.streamSettings.network")) || ["hysteria", "hysteria2", "wireguard"].contains(&p.s("outbound.protocol")) || mux_active(a.s(), p) }
fn tunnel() {
    let t = now(); let (ok, sum, since, weak, ports) = look(|a| (free(a), a.rt.sum, a.rt.since, a.st.b("links.weak.on") && a.st.b("links.weak.watch"), a.probe_ports())); let (came, went) = w(|w| { let r = (sum.vpn_down - w.got, sum.vpn_up - w.sent); w.got = sum.vpn_down; w.sent = sum.vpn_up; r });
    if !ok || t - since < 12_000 || came > 600.0 || came < 0.0 { return w(|w| w.heard = t); } // something came in: it works, however slow. A test of our own would only time out behind a big upload, and prove nothing
    let (silent, asking) = w(|w| { if went > 0.0 { w.asked = t; } if w.heard == 0 { w.heard = t; } (t - w.heard, t - w.asked < 6000) }); if silent < if asking || weak { 6000 } else { 15_000 } || went > 40_000.0 && silent < 25_000 { return; } // a big upload fills the line; the answers come when it is through
    let (ms, net) = nettools::health(ports.0, ports.1, 8000); if ms.is_some() { return w(|w| w.heard = now()); } if !net || !look(|a| free(a)) || w(|w| now() - w.last < 20_000) { return; } w(|w| w.last = now()); rescue(); // without any internet there is nothing to change here
}
fn rescue() {
    let Some((p, cur, others, pool)) = with(|a| { let p = a.active()?; if p.b("none") { return None; } let cur = a.running(&p); if !p.b("auto") { flow::forget_hosts(a, &cur); } let others: Vec<Value> = if p.b("auto") || a.s().at("failover") == &Value::Bool(false) { vec![] } else { a.profiles().iter().filter(|x| x.s("id") != cur.s("id") && !is_notice(x) && x.at("outbound").is_object()).cloned().collect() }; Some((p, cur, others, a.rt.conn_pool.clone().unwrap_or_default())) }) else { return }; // it may have moved
    let list: Vec<Value> = if p.b("auto") { pool.clone() } else { std::iter::once(cur.clone()).chain(others.iter().cloned()).take(40).collect() }; if list.is_empty() { return; } let Some(res) = ask(&list) else { return }; if !look(|a| a.rt.connected && !a.rt.busy) { return; } let ping = |x: &Value| res.get(x.s("id")).and_then(|r| measure::val(r, "ping")); let best = |l: &[Value]| l.iter().enumerate().filter_map(|(i, x)| ping(x).map(|v| (i, v))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0);
    if p.b("auto") { let Some(i) = best(&pool) else { return }; let tag = format!("auto-{i}"); for (port, b, t) in look(|a| measure::point(a, &tag)) { if let Err(e) = core::balancer(port, &b, &t) { return log(format!("[Watch] {e}")); } } let n = pool[i].s("name").to_string(); with(|a| { a.rt.auto_pick = Some(tag); a.rt.auto_now = Some((n.clone(), format!("{} ms", ping(&pool[i]).unwrap_or(0.0) as i64))); a.rt.bench_at = 0; }); return log(format!("The server stopped answering; Auto moved to {n}")); }
    if ping(&cur).is_some() { if look(|a| shares(a, &cur)) && flow::apply_live(&p, &["proxy", "s.proxy"]) { log(format!("Connections to {} were stuck; opened new ones", cur.s("name"))); } return; }
    if look(|a| a.rt.stand_in.is_some()) && ping(&p).is_some() { return stand_in(None); } if let Some(i) = best(&others) { return stand_in(Some(others[i].clone())); } if cur.s("id") == p.s("id") && w(|w| std::mem::replace(&mut w.told, p.s("id").into()) != p.s("id")) { with(|a| a.toast(&format!("{} doesn’t answer{}", p.s("name"), if others.is_empty() { "" } else { ", and neither do your other servers" }), 2)); }
}
/// another server carries the traffic for a while; None: back to the chosen one
fn stand_in(x: Option<Value>) {
    let Some((p, was)) = with(|a| { let p = a.active()?; if p.b("auto") || p.b("none") { return None; } let n = x.filter(|x| x.s("id") != p.s("id")); Some((p, std::mem::replace(&mut a.rt.stand_in, n))) }) else { return }; if !flow::apply_live(&p, &[]) { return with(|a| a.rt.stand_in = was); }
    let n = p.s("name").to_string(); let (msg, away) = with(|a| { let m = match &a.rt.stand_in { Some(x) => (format!("{n} doesn’t answer. Using {} until it’s back", x.s("name")), true), None => (format!("{n} is back"), false) }; a.toast(&m.0, !m.1 as u8); m }); log(&msg); if !win::shown() { tray::notify("V2Link", &msg, away); } w(|w| { w.back_at = now(); w.wait = 45_000; w.good = 0; }); tray::update();
}
/// is the chosen server back? Asked less and less often; it has to answer twice
fn look_back() {
    let Some(p) = look(|a| if free(a) && a.rt.stand_in.is_some() { a.active() } else { None }) else { return }; if w(|w| now() - w.back_at < w.wait) { return; } w(|w| w.back_at = now()); let Some(res) = ask(std::slice::from_ref(&p)) else { return }; let ok = res.get(p.s("id")).map_or(false, |r| r.b("ping")); if w(|w| { if ok { w.wait = 15_000; w.good += 1; w.good >= 2 } else { w.good = 0; w.wait = (w.wait as f64 * 1.6).min(300_000.0) as i64; false } }) { stand_in(None); }
}
/// In Whole PC mode every program asks V2Link for the addresses of sites. Asked outside the VPN, some networks simply don’t answer, and then nothing opens although the VPN works. Twice without any answer: from then on the questions go through the VPN
fn names() {
    let t = now(); let every = w(|w| if w.no_names > 0 { 4000 } else { 30_000 }); let Some(p) = look(|a| { let p = a.active()?; (a.rt.connected && !a.rt.busy && a.rt.mode == "tun" && a.rt.dns_vpn.is_empty() && a.s().at("dnsViaVpn") == &Value::Bool(false) && !p.b("none") && t - a.rt.since > 5000).then_some(p) }) else { return }; if w(|w| t - w.names_at < every) { return; }
    let r = dns::resolve(&flow::odd_name(), 4000); w(|w| w.names_at = now()); if r.is_some() { return w(|w| w.no_names = 0); } if w(|w| { w.no_names += 1; w.no_names < 2 }) { return; } // "there is no such name" is an answer too
    with(|a| { a.rt.dns_vpn = "live".into(); a.rt.dns_vpn_key = a.dns_key(); }); if !flow::apply_live(&p, &[]) { with(|a| a.rt.dns_vpn.clear()); return w(|w| w.no_names = 0); } let msg = "Name lookups got no answer outside the VPN, so they go through it now"; with(|a| { let net = a.main_link(); a.st.put("namesDead", json!({ "net": net, "at": now() })); a.save(); a.toast(msg, 1); }); log(msg); // the next start does it from the beginning
}
