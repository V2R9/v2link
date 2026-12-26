//! Servers: the list, adding, editing, subscriptions.
use crate::app::{bare, form_row, with, App};
use crate::engine::sys::go;
use crate::engine::{files, http, net};
use crate::flow::{self, is_notice, is_udp};
use crate::logic::common::*;
use crate::logic::json::*;
use crate::logic::parser::{self, Res};
use crate::logic::{qr, text};
use crate::ui::node::text as label;
use crate::ui::{gfx::*, node::*, parts::*, theme::th};
use crate::{col, kids, over, row, tray, win};
use std::sync::Arc;

fn sorted<'a>(a: &'a App, mut l: Vec<&'a Value>) -> Vec<&'a Value> {
    match a.st.s("sort") { "name" => l.sort_by_key(|p| p.s("name").to_lowercase()), "latency" => l.sort_by_key(|p| match a.st.at("latency").get(p.s("id")).and_then(number) { None => 1_000_000_000, Some(v) if v < 0.0 => 100_000_000, Some(v) => v as i64 }), "speed" => { let v = |p: &Value| { let r = a.st.at("bench.res").get(p.s("id")).cloned().unwrap_or(Value::Null); (r.f("down.mbps") * 100.0) as i64 }; l.sort_by_key(|p| -v(p)); } _ => {} }
    let f: Vec<&str> = a.st.a("favs").iter().filter_map(|x| x.as_str()).collect(); if !f.is_empty() { l.sort_by_key(|p| !f.contains(&p.s("id"))); } l
}
fn mbps(v: f64) -> String { if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") } }
fn speed_text(a: &App, id: &str) -> String { let Some(r) = a.st.at("bench.res").get(id) else { return String::new() }; let mut l = vec![]; for (k, s) in [("down", "↓"), ("up", "↑")] { if r.b(k) { l.push(format!("{s} {}", mbps(r.f(&format!("{k}.mbps"))))); } } l.join("  ") }
fn circle(on: bool, live: bool) -> Node { pen(move |p, r, s| { let t = th(); let c = if live { t.green } else { t.accent }; let k = p.tween(s.id, 30, on as i32 as f32, 200.0); if live { p.fill(R::new(r.x - 4.0, r.y - 4.0, r.w + 8.0, r.h + 8.0), 14.0, c.a(0.16 * k)); } p.fill(r, 10.0, c.a(k)); p.line(r, 10.0, 1.5, t.line2.mix(c, k)); if k > 0.3 { p.icon("check", r.inset(4.0), if live { t.card } else { t.on_accent }); } }).size(20.0) }

pub fn view(a: &App, u: &Ui) -> Node {
    let t = th(); let q = a.val("servers/q").trim().to_lowercase(); let spin = |k: &'static str, n: Node| if a.rt.spin.contains(k) { over![spinner(15.0)].al(Al::Mid).size(32.0).rad(9.0).bg(t.fill).line(t.line) } else { n };
    let acts = kids![spin("ping", icon_btn("bolt", "Test the ping of every server", |a| { let l = a.profiles().to_vec(); ping(a, l); })), icon_btn("gauge", "Test ping, download, upload and calls of all servers at once", |a| a.go("tools:servers")), spin("subs", icon_btn("refresh", "Update subscriptions", update_click)), btn_i("plus", "Add servers", B::Filled, open_add)]; let sub = "Pick one, or let Auto keep you on the best";
    if a.profiles().is_empty() { return page("servers", "Servers", sub, acts, kids![empty("globe", "No servers", "Add a server link, a subscription or an Outline key.", btn("Add servers", B::Filled, open_add)), without(a)], true); }
    let cur = first(&[a.st.s("sort"), "manual"]); let mut body = kids![row![search("servers/q", a.val("servers/q"), "Search servers", |a, s| a.set_val("servers/q", s)).grow(), seg_tips("servers/sort", &[("manual", "As added", ""), ("name", "Name", ""), ("latency", "Ping", ""), ("speed", "Speed", "By the last test of all servers")], &cur, true, false, |a, v| { a.st.put("sort", v); a.save(); })].gap(10.0)]; let mut y = 34.0;
    if q.is_empty() && a.profiles().len() > 1 {
        let on = a.st.s("activeId") == "auto"; let from = first(&[a.s().s("autoPool"), "all"]); let mut l: Vec<(String, String)> = vec![("all".into(), "All servers".into()), ("mine".into(), "My servers".into())]; l.extend(a.st.a("subs").iter().map(|s| (s.s("id").to_string(), s.s("name").to_string())));
        let say = match &a.rt.auto_now { Some((n, x)) if on && a.rt.connected => format!("Using {n} · {x}"), _ => match a.s().s("autoBy") { "down" => "Uses the server with the fastest download", "up" => "Uses the server with the fastest upload", "voice" => "Uses the best server for voice and games", _ => "Uses the fastest server that works, and switches if it fails" }.into() };
        body.push(card(kids![pick_row(on, on && a.rt.connected, "Auto · Best server", &say, kids![select("servers/pool", l, &from, 150.0, |a, v| a.patch(json!({ "autoPool": v }))), tag("auto", t.green)]).key("srv/auto").on(|a| a.select("auto"))]).top(12.0)); y += 70.0;
    }
    let mut groups: Vec<(String, String, Option<&Value>)> = vec![(String::new(), "My servers".into(), None)]; groups.extend(a.st.a("subs").iter().map(|s| (s.s("id").to_string(), s.s("name").to_string(), Some(s)))); let mut any = false;
    for (id, name, s) in groups {
        let l: Vec<&Value> = a.profiles().iter().filter(|p| p.s("subId") == id && (q.is_empty() || p.s("name").to_lowercase().contains(&q) || p.s("address").to_lowercase().contains(&q))).collect(); if l.is_empty() && (s.is_none() || !q.is_empty()) { continue; } any = true; let l = sorted(a, l);
        let gone = id.clone(); body.push(row![section(&if s.is_some() { format!("{name} · {}", l.len()) } else { name }, "").grow(), s.is_some().then(|| link("Remove", move |a| remove_sub(a, &gone)).mar(16.0, 2.0, 0.0, 0.0))]); y += 50.0;
        if let Some(s) = s { let txt = usage_text(s); if !txt.is_empty() { let (used, all) = (s.f("usage.upload") + s.f("usage.download"), s.f("usage.total")); let part = if all > 0.0 { used / all } else { 0.0 }; let soon = s.b("usage.expire") && s.i("usage.expire") * 1000 - now() < 3 * 86_400_000; let c = if part >= 0.9 || soon { t.orange } else { t.label2 }; body.push(row![label(txt).px(12.0).fg(c).fix(), (all > 0.0).then(|| meter(&format!("use/{id}"), part as f32, if c == t.orange { c } else { t.accent }, 4.0).w(180.0))].gap(10.0).pad4(0.0, 2.0, 10.0, 2.0)); y += 27.0; } }
        if l.is_empty() { body.push(card(kids![label("No servers in this subscription.").px(12.5).mid().fg(t.label2).pad2(18.0, 16.0)])); y += 54.0; continue; }
        const H: f32 = 53.0; let (from, to) = u.span("page/servers", l.len(), H, y); let mut rows = vec![]; if from > 0 { rows.push(space(from as f32 * H).h(from as f32 * H)); } for (i, p) in l.iter().enumerate().take(to).skip(from) { if i > 0 { rows.push(sep(46.0)); } else { rows.push(space(1.0)); } rows.push(server(a, u, p)); } if to < l.len() { rows.push(space((l.len() - to) as f32 * H)); } for r in &mut rows { r.s.w = if r.kids.is_empty() && r.s.bg == NONE { 1.0 } else { r.s.w }; } y += l.len() as f32 * H; body.push(card(rows));
    }
    if !any { body.push(label("No matches.").mid().fg(t.label2).pad2(24.0, 0.0)); } if q.is_empty() { body.push(without(a)); } page("servers", "Servers", sub, acts, body, true)
}
fn pick_row(on: bool, live: bool, name: &str, sub: &str, end: Vec<Node>) -> Node { let t = th(); let mut v = vec![circle(on, live), titles(name, sub)]; v.extend(end); let mut n = Node::new(K::Row, v).al(Al::Mid).gap(12.0).minh(52.0).pad2(6.0, 14.0).hover(t.fill).rad(10.0); n.s.inset = 3.0; if on { n = n.bg(t.accent.a(0.05)); } n }
fn without(a: &App) -> Node { let on = a.st.s("activeId") == "direct"; col![section("Without a server", ""), card(kids![pick_row(on, on && a.rt.connected, "No VPN", "V2Link’s DNS, block lists, rules and two connections at once, with your own address. With Fragment on, it opens some filtered sites too", vec![]).key("srv/none").on(|a| a.select("direct"))])] }
fn server(a: &App, u: &Ui, p: &Value) -> Node {
    let t = th(); let id = p.s("id").to_string(); let key = format!("srv/{id}"); let on = a.st.s("activeId") == id; let over_it = u.over(&key); let fav = a.st.a("favs").iter().any(|x| x == id.as_str()); let mut end = vec![];
    if over_it {
        let i = id.clone(); let mut s = mini("star", if fav { "Remove from favourites" } else { "Keep at the top" }, move |a| { let i = i.clone(); let l = a.st.list("favs"); if fav { l.retain(|x| x != i.as_str()); } else { l.push(i.into()); } a.save(); }); if fav { s.s.fg = t.orange; } end.push(s); end.push(tag(&super::home::proto(p), t.label2)); let mut acts = vec![]; for (ic, tip, act) in [("bolt", "Test the ping", 0), ("copy", "Copy the link", 1), ("edit", "Edit", 2), ("trash", "Delete", 3)] { let i = id.clone(); acts.push(mini(ic, tip, move |a| action(a, act, &i))); } end.push(Node::new(K::Row, acts).gap(1.0).fix());
    } else {
        let sp = speed_text(a, &id); if !sp.is_empty() { end.push(label(sp).px(11.5).fg(t.label2).fix().tip("Mbps in the last test")); } end.push(tag(&super::home::proto(p), t.label2)); let lat = a.st.at("latency").get(&id).and_then(number); let (s, c) = match lat { None => (if is_udp(p) { "UDP".into() } else { String::new() }, t.label3), Some(v) if v < 0.0 => ("timeout".into(), t.red), Some(v) => (format!("{v:.0} ms"), if v < 300.0 { t.green } else if v < 800.0 { t.orange } else { t.red }) }; end.push(label(s).mono().px(12.0).wt(500).right().fg(c).w(62.0));
    }
    let mut n = pick_row(on, on && a.rt.connected, p.s("name"), &format!("{}:{}", p.s("address"), p.text("port")), end); if let K::Text(s) = &mut n.kids[1].kids[1].k { s.lines = 1; } if fav && !over_it { let name = std::mem::replace(&mut n.kids[1].kids[0], space(0.0)); n.kids[1].kids[0] = row![name, Node::new(K::Icon("star", true), vec![]).size(13.0).fg(t.orange)].gap(5.0).al(Al::Mid); }
    let (i, j, k) = (id.clone(), id.clone(), id); n.h(52.0).key(&key).on(move |a| a.select(&i)).twice(move |a| open_editor(a, Some(&j))).menu(move |a| context(a, &k))
}
fn context(a: &mut App, id: &str) {
    let r = a.at; let i = |n: u8| { let id = id.to_string(); move |a: &mut App| action(a, n, &id) };
    a.open_menu(r, vec![MenuItem::new("power", "Connect", i(4)), MenuItem::new("edit", "Edit…", i(2)), MenuItem::new("copy", "Copy the link", i(1)), MenuItem::new("qr", "Show a QR code", i(5)), MenuItem::new("bolt", "Test the ping", i(0)), MenuItem::new("trash", "Delete", i(3)).danger().cut()], false);
}
fn action(a: &mut App, what: u8, id: &str) {
    let Some(p) = a.profile(id).cloned() else { return }; let id = id.to_string();
    match what {
        0 => ping(a, vec![p]), 1 => { win::copy(&parser::to_link(&p)); a.toast("Link copied", 1); } 2 => open_editor(a, Some(&id)), 4 => { a.select(&id); if !a.rt.connected { flow::connect_click(a); } } 5 => show_qr(a, p.s("name"), &parser::to_link(&p), "Scan with V2Link or any V2Ray / Xray app on your phone."),
        _ => a.confirm("Delete server?", &format!("“{}” will be removed.", p.s("name")), "Delete", true, move |a| { a.st.list("profiles").retain(|x| x.s("id") != id); lost_one(a, &id); }),
    }
}
/// the chosen server may be gone
fn lost_one(a: &mut App, id: &str) { if a.st.s("activeId") == id { let n = a.profiles().first().map(|p| p.at("id").clone()).unwrap_or(Value::Null); a.st.put("activeId", n); if a.rt.connected { go(|| flow::disconnect(false)); } } a.save(); tray::update(); }

pub fn ping(a: &mut App, l: Vec<Value>) {
    let l: Vec<(String, String, u16)> = l.iter().filter(|p| !is_udp(p) && !is_notice(p)).map(|p| (p.s("id").to_string(), p.s("address").to_string(), p.i("port") as u16)).collect(); if l.is_empty() || !a.rt.spin.insert("ping") { return; }
    go(move || { net::tcping(l, 3000, |id, v| with(|a| { if let Some(m) = a.st.slot("latency").as_object_mut() { m.insert(id.into(), v.into()); } })); with(|a| { a.rt.spin.remove("ping"); a.save(); }); });
}

// ---------- subscriptions ----------
fn host_name(u: &str) -> String { u.split_once("://").map(|x| x.1.split(['/', '?', ':']).next().unwrap().to_string()).filter(|h| !h.is_empty()).unwrap_or("Subscription".into()) }
struct Sub { body: String, usage: Value, title: String, interval: i64, support: String }
/// a subscription with the headers most panels send: how much was used, when it ends, its name
fn fetch(url: &str) -> Res<Sub> {
    let port = with(|a| a.own_proxy()); let r = http::get(url, port, 25_000)?; let mut u = json!({}); for p in r.header("subscription-userinfo").unwrap_or_default().split([';', ',']) { if let Some((k, v)) = p.trim().split_once('=') { let k = k.trim().to_lowercase(); if ["upload", "download", "total", "expire"].contains(&k.as_str()) { if let Some(n) = int(v) { u.put(&k, n); } } } }
    let t = r.header("profile-title").unwrap_or_default(); let title = match t.get(..7) { Some(x) if x.eq_ignore_ascii_case("base64:") => text::b64decode(&t[7..]).unwrap_or_default(), _ => t }; let s = r.header("support-url").unwrap_or_default();
    Ok(Sub { body: r.text(), usage: if u.as_object().unwrap().is_empty() { Value::Null } else { u }, title: title.trim().chars().take(60).collect(), interval: r.header("profile-update-interval").and_then(|x| int(&x)).unwrap_or(0), support: if s.starts_with("http") { s } else { String::new() } })
}
fn note(s: &mut Value, f: &Sub) {
    s.put("usage", f.usage.clone()); if !f.title.is_empty() { s.put("name", f.title.clone()); } s.put("interval", f.interval); s.put("support", f.support.clone()); if f.usage.is_null() { return; }
    let (used, all, end) = (f.usage.f("upload") + f.usage.f("download"), f.usage.f("total"), f.usage.i("expire")); let today = super::day(now()); if (all > 0.0 && used / all > 0.9 || end > 0 && end * 1000 - now() < 3 * 86_400_000) && s.s("warnedAt") != today { s.put("warnedAt", today); tray::notify(s.s("name"), &usage_text(s), false); }
}
pub fn usage_text(s: &Value) -> String {
    let u = s.at("usage"); if !u.is_object() { return String::new(); } let used = text::bytes(u.f("upload") + u.f("download")); let mut l = vec![if u.b("total") { format!("{used} of {} used", text::bytes(u.f("total"))) } else { format!("{used} used") }];
    if u.b("expire") { let d = ((u.i("expire") * 1000 - now()) as f64 / 86_400_000.0).ceil() as i64; l.push(match d { d if d < 0 => "Expired".into(), 0 => "Expires today".into(), 1 => "Expires tomorrow".into(), d => format!("Expires in {d} days") }); } l.join(" · ")
}
fn add_sub(url: &str) -> Res<(usize, Vec<String>)> {
    if with(|a| a.st.a("subs").iter().any(|s| s.s("url") == url)) { let (n, e) = update(Some(url)); return if n == 0 { Err(e.into_iter().next().unwrap_or("Nothing new".into())) } else { Ok((n, e)) }; }
    let f = fetch(url)?; let (mut l, bad) = parser::parse_input(&f.body); if l.is_empty() { return Err(bad.into_iter().next().unwrap_or("Subscription is empty".into())); } let mut s = json!({ "id": uid(), "url": url, "name": host_name(url), "updatedAt": now() }); note(&mut s, &f); for p in &mut l { p.put("id", uid()); p.put("subId", s.s("id")); } let n = l.len();
    with(|a| { a.st.list("subs").push(s); if !a.st.b("activeId") { a.st.put("activeId", l[0].s("id")); } a.st.list("profiles").extend(l); a.save(); }); Ok((n, bad))
}
/// (worker) reads the subscriptions again; servers keep their place in V2Link when they are still there
pub fn update(only: Option<&str>) -> (usize, Vec<String>) {
    let subs: Vec<Value> = with(|a| a.st.a("subs").iter().filter(|s| only.map_or(true, |u| s.s("url") == u)).cloned().collect()); let (mut n, mut bad) = (0, vec![]);
    for s in subs {
        let f = match fetch(s.s("url")).and_then(|f| { let (l, _) = parser::parse_input(&f.body); if l.is_empty() { Err("empty response".to_string()) } else { Ok((f, l)) } }) { Ok(x) => x, Err(e) => { bad.push(format!("{}: {e}", s.s("name"))); continue; } }; let (f, l) = f; n += l.len(); let id = s.s("id").to_string();
        with(|a| {
            let old: Vec<Value> = a.profiles().iter().filter(|p| p.s("subId") == id).cloned().collect(); let fresh: Vec<Value> = l.into_iter().map(|mut p| { let was = old.iter().find(|o| o.b("link") && o.s("link") == p.s("link") || o.s("name") == p.s("name")); p.put("id", was.map_or_else(uid, |o| o.s("id").into())); if was.map_or(false, |o| o.b("noMux")) { p.put("noMux", true); } p.put("subId", id.clone()); p }).collect();
            let act = a.st.s("activeId").to_string(); if old.iter().any(|o| o.s("id") == act) && !fresh.iter().any(|o| o.s("id") == act) { a.st.put("activeId", fresh[0].s("id")); } let l = a.st.list("profiles"); l.retain(|p| p.s("subId") != id); l.extend(fresh); if let Some(x) = a.st.list("subs").iter_mut().find(|x| x.s("id") == id) { note(x, &f); x.put("updatedAt", now()); } a.save();
        });
    }
    with(|a| { a.st.put("subsCheckedAt", now()); a.save(); }); tray::update(); (n, bad)
}
pub fn update_click(a: &mut App) { if a.st.a("subs").is_empty() { return a.toast("No subscriptions yet", 0); } if !a.rt.spin.insert("subs") { return; } go(|| { let (n, bad) = update(None); with(|a| { a.rt.spin.remove("subs"); if n == 0 && !bad.is_empty() { a.toast(&bad[0], 2); } else { a.toast(&format!("Updated {}{}", text::plural(n, "server"), if bad.is_empty() { String::new() } else { format!(" · {} failed", bad.len()) }), if bad.is_empty() { 1 } else { 0 }); } }); }); }
fn remove_sub(a: &mut App, id: &str) { let Some(s) = a.st.a("subs").iter().find(|s| s.s("id") == id) else { return }; let (name, id) = (s.s("name").to_string(), id.to_string()); a.confirm("Remove subscription?", &format!("“{name}” and its servers will be removed."), "Remove", true, move |a| { let act = a.st.s("activeId").to_string(); let was = a.profiles().iter().any(|p| p.s("subId") == id && p.s("id") == act); a.st.list("profiles").retain(|p| p.s("subId") != id); a.st.list("subs").retain(|s| s.s("id") != id); lost_one(a, if was { &act } else { "" }); }); }

// ---------- adding ----------
const HINT: &str = "Paste links (vless://, vmess://, trojan://, ss://, ssconf://, hysteria2://, wireguard://), a subscription URL, a WireGuard .conf or an Xray JSON config. You can also drop a file here.";
const FILES: &str = "Config files|*.txt;*.json;*.conf;*.yaml|All files|*.*";
pub fn open_add(a: &mut App) { a.set_val("add/msg", ""); a.open_sheet("add", "Add servers", Some(("Add", Arc::new(|a: &mut App| { let t = a.val("add/text").to_string(); import(a, &t); }))), add_body); win::focus("add/text"); }
fn add_body(a: &App, _: &Ui) -> Vec<Node> {
    let t = th(); let m = a.val("add/msg"); let (c, m) = match m.chars().next() { Some('1') => (t.green, &m[1..]), Some('2') => (t.orange, &m[1..]), Some('3') => (t.red, &m[1..]), _ => (t.label2, m) }; let mut hint = label(HINT).px(12.0).mono().lines(0).lh(1.5).fg(t.label3); hint.s.alpha = 1.0; let empty = a.val("add/text").is_empty();
    kids![over![a.field("add/text", "").area(190.0), empty.then(|| hint.abs(12.0, 9.0, 12.0, f32::NAN))], row![btn_i("clip", "Paste", B::Gray, |a| { let c = win::clipboard(); a.set_val("add/text", &c); }).share(1.0), btn_i("folder", "Open a file", B::Gray, |_| go(|| if let Some(t) = files::open_text(FILES) { with(|a| { a.set_val("add/text", &t); import(a, &t); }); })).share(1.0)].gap(8.0).top(10.0), btn_i("keys", "Fill in by hand", B::Tint, |a| open_editor(a, None)).top(8.0),
        Node::new(K::Wrap, ["VLESS", "Reality", "VMess", "Trojan", "Shadowsocks", "Outline", "Hysteria2", "WireGuard", "Subscription", "Xray JSON", "SIP008"].iter().map(|x| label(*x).px(11.0).fix().fg(t.label2).pad2(2.0, 8.0).rad(99.0).bg(t.fill)).collect()).gap(5.0).top(14.0), (!m.is_empty()).then(|| label(m).px(12.0).lines(8).fg(c).top(12.0))]
}
pub fn import(a: &mut App, t: &str) {
    let t = t.trim().to_string(); if t.is_empty() { return a.set_val("add/msg", "3Nothing to add."); } if restore(a, &t) { return; } if !a.rt.spin.insert("import") { return; } a.set_val("add/msg", "Working…");
    go(move || {
        let json = t.starts_with(['{', '[']); let (mut l, mut bad, mut plain, mut subs) = (vec![], vec![], vec![], 0usize);
        for line in if json { vec![t.as_str()] } else { t.lines().collect() } { let x = line.trim(); if x.is_empty() { continue; } let short = |e: String| format!("{e} — {}…", x.chars().take(36).collect::<String>());
            if let Some((u, n)) = (!json).then(|| parser::ssconf(x)).flatten() { match http::get(&u, with(|a| a.own_proxy()), 25_000).and_then(|r| parser::outline_dynamic(&r.text(), &n)) { Ok(mut p) => { p.put("dynamicUrl", u); p.put("link", x); l.push(p); } Err(e) => bad.push(short(e)) } }
            else if !json && x.get(..8).map_or(false, |h| h.to_lowercase().starts_with("http")) && x.contains("://") { match add_sub(x) { Ok((n, e)) => { subs += n; bad.extend(e); } Err(e) => bad.push(short(e)) } } else { plain.push(x); } }
        if !plain.is_empty() { let (p, e) = parser::parse_input(&plain.join("\n")); l.extend(p); bad.extend(e); } let n = l.len() + subs;
        with(|a| {
            a.rt.spin.remove("import"); for p in &mut l { p.put("id", uid()); } if !l.is_empty() { let id = l[0].s("id").to_string(); a.st.list("profiles").extend(l); if a.active().is_none() { a.st.put("activeId", id); } a.save(); } let more = if bad.is_empty() { String::new() } else { format!("\n{}", bad[..bad.len().min(5)].join("\n")) };
            a.set_val("add/msg", &format!("{}{}{more}", if n == 0 { 3 } else if bad.is_empty() { 1 } else { 2 }, if n > 0 { format!("Added {}.", text::plural(n, "server")) } else { "No servers were added.".into() })); if n > 0 { a.set_val("add/text", ""); a.toast(&format!("Added {}", text::plural(n, "server")), 1); if bad.is_empty() { a.sheet = None; a.go("servers"); } }
        }); tray::update();
    });
}
/// a V2Link backup is no server: it asks whether to bring everything back
pub fn restore(a: &mut App, t: &str) -> bool {
    let Ok(j) = serde_json::from_str::<Value>(t) else { return false }; if j.i("v2link_backup") != 1 { return false; } let n = j.a("profiles").len();
    a.confirm("Restore backup?", &format!("{}, rules and settings will replace your current data.", text::plural(n, "server")), "Restore", false, move |a| { if a.rt.connected { go(|| flow::disconnect(false)); } for k in ["profiles", "subs"] { a.st.put(k, j.a(k).to_vec()); } let mut s = j.at("settings").clone(); if !s.is_object() { s = json!({}); } if !s.b("theme") { s.put("theme", a.s().at("theme").clone()); } a.st.put("settings", normalize_settings(&s)); if j.b("firewall") { a.st.put("firewall", normalize_firewall(j.at("firewall"))); } if j.b("lan") { a.st.put("lan", j.at("lan").clone()); } let id = if j.b("activeId") { j.at("activeId").clone() } else { a.profiles().first().map(|p| p.at("id").clone()).unwrap_or(Value::Null) }; a.st.put("activeId", id); a.save(); a.sheet = None; a.look_changed(); tray::update(); a.toast("Backup restored", 1); }); true
}
/// something was opened with V2Link: it is shown first, never added silently
pub fn open_link(a: &mut App, l: &str) { let mut t = l.trim().to_string(); if t.is_empty() { return; } if ["v2net:", "v2lan:"].iter().any(|k| t.to_lowercase().starts_with(k)) { return super::lan::open_link(a, &t); } if let Some(r) = t.strip_prefix("v2link://") { if let Some((_, u)) = r.split_once("url=").or(r.split_once("link=")) { t = text::decode_or(u); } } a.go("servers"); open_add(a); a.set_val("add/text", &t); a.set_val("add/msg", "Opened from a link. Check it, then press Add."); }

pub fn show_qr(a: &mut App, title: &str, t: &str, hint: &str) {
    let Some(q) = qr::make(t) else { return a.toast("This is too long for a QR code", 2) }; let (q, t, hint) = (Arc::new(q), t.to_string(), hint.to_string()); let c = t.clone();
    a.open_sheet("qr", if title.is_empty() { "QR code" } else { title }, Some(("Copy", Arc::new(move |a: &mut App| a.copy(&c)))), move |_, _| { let q = q.clone(); kids![pen(move |p, r, _| { p.fill(r, 16.0, C::rgb(0xffffff)); let n = q.size; let k = ((r.w - 32.0) / n as f32 * 2.0).floor() / 2.0; let o = (r.w - k * n as f32) / 2.0; for y in 0..n { let mut x = 0; while x < n { if q.at(x, y) { let s = x; while x < n && q.at(x, y) { x += 1; } p.fill(R::new(r.x + o + s as f32 * k, r.y + o + y as f32 * k, (x - s) as f32 * k + 0.1, k + 0.1), 0.0, C::rgb(0x101214)); } else { x += 1; } } } }).size(300.0).own(Al::Mid).top(8.0), foot(&hint)] });
}

// ---------- the editor ----------
pub fn open_editor(a: &mut App, id: Option<&str>) {
    let p = id.and_then(|i| a.profile(i)).cloned(); let mut f = match &p { Some(p) => parser::fields(p.at("outbound")), None => json!({ "protocol": "vless", "network": "tcp", "security": "reality", "encryption": "none", "fp": "chrome", "method": "chacha20-ietf-poly1305", "mode": "auto", "headerType": "none", "vmessSecurity": "auto", "alterId": "0", "port": "443" }) };
    f.put("name", p.as_ref().map_or("", |p| p.s("name"))); let f2 = f.text("alterId"); f.put("alterId", f2); let json_only = p.as_ref().map_or(false, |p| ["hysteria", "wireguard"].contains(&p.s("outbound.protocol"))); let ob = p.as_ref().map_or_else(|| parser::from_fields(&f, &Value::Null), |p| p.at("outbound").clone());
    a.draft = json!({ "id": id.unwrap_or(""), "f": f, "json": serde_json::to_string_pretty(&ob).unwrap(), "view": if json_only { "json" } else { "form" }, "only": json_only, "locked": p.as_ref().map_or(false, |p| p.b("dynamicUrl")), "ping": "" }); a.open_sheet("server", if p.is_some() { "Edit server" } else { "New server" }, Some(("Save", Arc::new(save_editor))), editor);
}
fn base(a: &App) -> Value { a.profile(a.draft.s("id")).map_or(Value::Null, |p| p.at("outbound").clone()) }
fn editor(a: &App, _: &Ui) -> Vec<Node> {
    let d = &a.draft; let f = d.at("f"); let lock = d.b("locked"); let form = d.s("view") == "form"; let mut v = vec![]; if !d.b("only") { v.push(seg_tips("ed/view", &[("form", "Fields", ""), ("json", "JSON", "")], d.s("view"), false, true, |a, v| { if v == "json" { let ob = parser::from_fields(a.draft.at("f"), &base(a)); a.draft.put("json", serde_json::to_string_pretty(&ob).unwrap()); } else { match serde_json::from_str::<Value>(a.draft.s("json")) { Ok(ob) => { let name = a.draft.s("f.name").to_string(); let mut f = parser::fields(&ob); f.put("name", name); a.draft.put("f", f); } Err(_) => return a.toast("Invalid JSON", 2) } } a.draft.put("view", v); })); }
    if !form { v.push(field("ed/json", d.s("json"), "", |a, s| a.draft.put("json", s)).area(300.0).typed(F::Mono, 11.0).top(10.0)); v.push(foot("The Xray outbound for this server.")); }
    else {
        let txt = |k: &'static str, l: &str, hint: &str| form_row(l, bare(&format!("ed/{k}"), f.s(k), hint, move |a, s| a.draft.put(&format!("f.{k}"), s))); let sel = |k: &'static str, l: &str, o: &[(&str, &str)]| form_row(l, select(&format!("ed/{k}"), o.iter().map(|x| (x.0.to_string(), x.1.to_string())).collect(), f.s(k), 210.0, move |a, s| a.draft.put(&format!("f.{k}"), s))); let same = |k: &'static str, l: &str, o: &[&'static str]| sel(k, l, &o.iter().map(|x| (*x, *x)).collect::<Vec<_>>()); let (pr, net, sec) = (f.s("protocol"), f.s("network"), f.s("security")); let off = |n: Node| if lock { n.alpha(0.45) } else { n };
        let mut g = kids![txt("name", "Name", "")]; if !lock { g.push(sel("protocol", "Protocol", &[("vless", "VLESS"), ("vmess", "VMess"), ("trojan", "Trojan"), ("shadowsocks", "Shadowsocks")])); g.push(txt("address", "Address", "")); g.push(txt("port", "Port", "")); }
        if matches!(pr, "vless" | "vmess") { g.push(txt("id", "UUID", "")); } if pr == "vless" { g.push(sel("flow", "Flow", &[("", "None"), ("xtls-rprx-vision", "xtls-rprx-vision"), ("xtls-rprx-vision-udp443", "xtls-rprx-vision-udp443")])); g.push(txt("encryption", "Encryption", "none")); } if pr == "vmess" { g.push(txt("alterId", "Alter ID", "0")); g.push(same("vmessSecurity", "Security", &["auto", "aes-128-gcm", "chacha20-poly1305", "none", "zero"])); }
        if matches!(pr, "trojan" | "shadowsocks") && !lock { g.push(txt("password", "Password", "")); } if pr == "shadowsocks" { g.push(off(same("method", "Method", &["chacha20-ietf-poly1305", "aes-256-gcm", "aes-128-gcm", "xchacha20-ietf-poly1305", "2022-blake3-aes-128-gcm", "2022-blake3-aes-256-gcm", "2022-blake3-chacha20-poly1305", "none"]))); } v.push(section("General", "").top(16.0)); v.push(group(g));
        if pr != "shadowsocks" {
            let mut g = kids![sel("network", "Network", &[("tcp", "TCP (RAW)"), ("ws", "WebSocket"), ("grpc", "gRPC"), ("xhttp", "XHTTP"), ("httpupgrade", "HTTPUpgrade"), ("kcp", "mKCP"), ("http", "HTTP/2")])]; if matches!(net, "ws" | "httpupgrade" | "xhttp" | "http") || net == "tcp" && f.s("headerType") == "http" { g.push(txt("path", "Path", "/")); g.push(txt("host", "Host", "")); } if net == "grpc" { g.push(txt("serviceName", "Service name", "")); } if matches!(net, "grpc" | "xhttp") { g.push(same("mode", "Mode", &["auto", "gun", "multi", "packet-up", "stream-up", "stream-one"])); } if matches!(net, "tcp" | "kcp") { g.push(same("headerType", "Header", &["none", "http", "srtp", "utp", "wechat-video", "dtls", "wireguard"])); } if net == "kcp" { g.push(txt("seed", "Seed", "")); } v.push(section("Transport", "")); v.push(group(g));
            let mut g = kids![sel("security", "Security", &[("none", "None"), ("tls", "TLS"), ("reality", "Reality")])]; if sec != "none" { g.push(txt("sni", "SNI", "")); g.push(sel("fp", "Fingerprint", &["", "chrome", "firefox", "safari", "ios", "android", "edge", "360", "qq", "random", "randomized", "randomizednoalpn", "unsafe"].map(|x| (x, if x.is_empty() { "default" } else { x })))); } if sec == "tls" { g.push(txt("alpn", "ALPN", "h2,http/1.1")); g.push(form_row("Allow insecure", switch("ed/insecure", f.b("allowInsecure"), |a| { let v = !a.draft.b("f.allowInsecure"); a.draft.put("f.allowInsecure", v); }))); g.push(txt("pcs", "Certificate pin", "SHA-256 (optional)")); } if sec == "reality" { g.push(txt("pbk", "Public key", "")); g.push(txt("sid", "Short ID", "")); g.push(txt("spx", "SpiderX", "")); } v.push(section("Security", "")); v.push(group(g));
        }
        if lock { v.push(foot("This is an Outline key that can change. V2Link fetches the current server each time you connect, so the connection can’t be edited.")); }
    }
    let id = d.s("id").to_string(); if !id.is_empty() { let act = |n: u8| { let id = id.clone(); move |a: &mut App| action(a, n, &id) }; let i = id.clone(); v.push(group(kids![go_item("", "Copy the link", "", "", act(1)), go_item("", "Show a QR code", "", "", act(5)), go_item("", "Test the ping", "", d.s("ping"), move |a| ping_one(a, &i)), go_item("", "Duplicate", "", "", |a| { let id = a.draft.s("id").to_string(); if let Some(mut c) = a.profile(&id).cloned() { c.put("id", uid()); let n = format!("{} copy", c.s("name")); c.put("name", n); c.del("subId"); a.st.list("profiles").push(c); a.save(); a.sheet = None; a.toast("Duplicated", 1); } }), { let mut n = go_item("", "Delete server", "", "", act(3)); n.kids[0].kids[0].s.fg = th().red; n }]).top(14.0)); } v
}
fn ping_one(a: &mut App, id: &str) { let Some(p) = a.profile(id).cloned() else { return }; if is_udp(&p) { a.draft.put("ping", "UDP server: connect to test it"); return; } a.draft.put("ping", "…"); go(move || { net::tcping(vec![(p.s("id").into(), p.s("address").into(), p.i("port") as u16)], 3000, |id, v| with(|a| { a.draft.put("ping", if v < 0 { "timeout".into() } else { format!("{v} ms") }); if let Some(m) = a.st.slot("latency").as_object_mut() { m.insert(id.into(), v.into()); } a.save(); })); }); }
fn save_editor(a: &mut App) {
    let d = a.draft.clone(); let old = a.profile(d.s("id")).cloned(); let f = d.at("f");
    let ob = if old.as_ref().map_or(false, |o| o.b("dynamicUrl")) && d.s("view") == "form" { old.as_ref().unwrap().at("outbound").clone() } else if d.s("view") == "json" { match serde_json::from_str::<Value>(d.s("json")) { Ok(v) if v.b("protocol") => v, _ => return a.toast("Invalid JSON", 2) } } else { if !f.b("address") || int(f.s("port")).map_or(true, |p| !(1..=65535).contains(&p)) { return a.toast("Address and port are required", 2); } if matches!(f.s("protocol"), "vless" | "vmess") && !f.b("id") { return a.toast("UUID is required", 2); } parser::from_fields(f, &base(a)) };
    let (add, port) = parser::endpoint(&ob); let mut p = old.clone().unwrap_or(json!({ "id": uid() })); let name = first(&[f.s("name").trim(), &format!("{add}:{}", crate::logic::json::say(&port))]); let proto = if ob.s("protocol") == "hysteria" { "hysteria2".to_string() } else { ob.s("protocol").to_string() }; p.put("name", name); p.put("protocol", proto); p.put("address", add); p.put("port", port); p.put("outbound", ob); if !p.b("dynamicUrl") { let l = parser::to_link(&p); p.put("link", l); }
    let id = p.s("id").to_string(); let l = a.st.list("profiles"); match l.iter_mut().find(|x| x.s("id") == id) { Some(x) => *x = p, None => l.push(p) } if !a.st.b("activeId") { a.st.put("activeId", id.clone()); } a.save(); a.sheet = None; a.toast("Saved", 1); tray::update(); let act = a.st.s("activeId"); if act == id || act == "auto" { flow::reconnect_soon(a); }
}
