//! Ctrl+K: finds pages, settings and servers.
use crate::app::{with, App};
use crate::engine::timer::later;
use crate::flow;
use crate::logic::json::*;
use crate::ui::node::text as label;
use crate::ui::{gfx::*, node::*, parts::*, theme::th};
use crate::{col, kids, over, pages, row, win};
use std::sync::Arc;
struct It { l: String, more: String, kind: &'static str, icon: &'static str, f: H }
const PAGES: [(&str, &str, &str, &str); 26] = [("home", "Home", "home", "Page"), ("servers", "Servers", "globe", "Page"), ("rules", "Routing", "route", "Page"), ("dns", "DNS", "dns", "Page"), ("boost", "Internet Boost", "bolt", "Page"), ("firewall", "Firewall", "shield", "Page"), ("network", "Activity", "wave", "Page"), ("games", "Games", "pad", "Page"), ("lan", "LAN Party", "party", "Page"), ("perf", "Performance", "gauge", "Page"), ("tools", "Tools", "tools", "Page"), ("settings", "Settings", "gear", "Page"), ("logs", "Logs", "term", "Page"),
    ("firewall:ask", "Ask to connect", "shield", "Firewall"), ("firewall:lists", "Blocked apps, sites and ports", "shield", "Firewall"), ("firewall:kill", "Kill switch", "shield", "Firewall"), ("firewall:log", "Firewall history", "shield", "Firewall"), ("tools:speed", "Speed test", "tools", "Tools"), ("tools:servers", "Test all servers at once", "tools", "Tools"), ("tools:check", "Check-up and leak test", "tools", "Tools"), ("tools:services", "Which services open", "tools", "Tools"), ("tools:site", "Why a site does not open", "tools", "Tools"), ("tools:ping", "Ping and route", "tools", "Tools"), ("tools:devices", "Devices on my network", "tools", "Tools"), ("network:usage", "Data used by each app", "wave", "Activity"), ("network:conns", "Open connections", "wave", "Activity")];
fn all(a: &App) -> Vec<It> {
    let on = a.rt.connected; let mut l = vec![It { l: if on { "Disconnect" } else { "Connect" }.into(), more: String::new(), kind: "Action", icon: "power", f: Arc::new(flow::click) }]; for (to, n, i, k) in PAGES { l.push(It { l: n.into(), more: String::new(), kind: k, icon: i, f: Arc::new(move |a: &mut App| a.go(to)) }); }
    for s in pages::settings::sets(a) { let (id, ic) = (s.id, s.icon); for (t, m) in s.rows() { let q = t.clone(); l.push(It { l: t, more: m, kind: "Setting", icon: ic, f: Arc::new(move |a: &mut App| { a.go(&format!("settings:{id}")); a.rt.flash = q.clone(); later("flash", 1700, || with(|a| a.rt.flash.clear())); }) }); } }
    for p in a.profiles().iter().filter(|p| !flow::is_notice(p)).take(300) { let id = p.s("id").to_string(); l.push(It { l: p.s("name").into(), more: String::new(), kind: "Server", icon: "globe", f: Arc::new(move |a: &mut App| { a.select(&id); if !a.rt.connected { flow::connect_click(a); } a.go("home"); }) }); } l
}
fn found(a: &App) -> Vec<It> {
    let q = a.val("palette").trim().to_lowercase(); let w: Vec<&str> = q.split_whitespace().collect(); let mut l: Vec<(i32, It)> = all(a).into_iter().filter_map(|i| { let page = matches!(i.kind, "Page" | "Action"); if q.is_empty() { return page.then_some((1, i)); } let n = i.l.to_lowercase(); let t = format!("{n} {} {}", i.more, i.kind).to_lowercase(); if !w.iter().all(|x| t.contains(x)) { return None; } Some((if n.starts_with(&q) { 8 } else if n.contains(&q) { 5 } else { 1 } + page as i32, i)) }).collect(); l.sort_by_key(|x| -x.0); l.truncate(40); l.into_iter().map(|x| x.1).collect()
}
pub fn open(a: &mut App) { a.palette = Some(0); a.set_val("palette", ""); win::focus("palette"); }
fn run(a: &mut App, i: usize) { let l = found(a); a.palette = None; if let Some(x) = l.get(i) { (x.f)(a); } }
/// arrows and Enter while it is open; true: it was for the list
pub fn key(a: &mut App, vk: i32) -> bool { let Some(at) = a.palette else { return false }; let n = found(a).len(); match vk { 0x26 | 0x28 if n > 0 => { let i = (at + if vk == 0x28 { 1 } else { n - 1 }) % n; a.palette = Some(i); win::post(move |u| if let Some(s) = u.sc.get_mut(&hash("palette-list")) { let y = i as f32 * 36.0; if y < s.to { s.to = y; } if y + 36.0 > s.to + s.view { s.to = y + 36.0 - s.view; } }); true } 0x0D => { run(a, at); true } 0x1B => { a.palette = None; true } _ => false } }
pub fn view(a: &App, u: &Ui) -> Option<Node> {
    let at = a.palette?; let t = th(); let l = found(a); let rows: Vec<Node> = l.iter().enumerate().map(|(i, x)| row![icon(x.icon).size(16.0).fg(t.label2), label(x.l.as_str()).grow(), label(x.kind).px(11.5).fg(t.label3).fix()].gap(12.0).h(36.0).pad2(0.0, 12.0).rad(9.0).bg(if i == at { t.fill2 } else { NONE }).hover(if i == at { t.fill2 } else { t.fill }).key(&format!("pal/{i}")).on(move |a| run(a, i))).collect();
    let list = if rows.is_empty() { label("Nothing found.").fg(t.label2).pad2(18.0, 14.0) } else { let mut s = scroll("palette-list", Node::new(K::Col, rows)).maxh(330.0); s.s.grow = 0.0; s }; let mut f = field("palette", a.val("palette"), "Search pages, settings and servers", |a, s| { a.set_val("palette", s); a.palette = Some(0); }).typed(F::Text, 15.0).h(50.0).pad2(0.0, 14.0); f.s.bg = NONE; f.s.line = NONE; f.s.rad = 0.0; f.s.hline = NONE;
    let b = col![row![icon("search").size(17.0).fg(t.label3).mar(0.0, 0.0, 0.0, 16.0), f.grow()], sep(0.0), col![list].pad(6.0)].w(560.0f32.min(u.w - 40.0)).rad(16.0).bg(t.glass).line(t.line2).shadow().wall().key("palette-box").appear(140.0); let y = u.h * 0.13; Some(over![pen(|p, r, _| p.fill(r, 0.0, th().dim)).abs(0.0, 0.0, 0.0, 0.0), col![b].al(Al::Mid).pad4(y, 0.0, 0.0, 0.0)].wall().on(|a| a.palette = None).key("palette-wall"))
}
#[allow(dead_code)] fn _k() { let _ = kids![]; let _: Value = json!({}); }
