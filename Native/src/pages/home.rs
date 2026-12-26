//! The first page: the big button, the traffic, the few switches everybody needs.
use crate::app::App;
use crate::engine::sys::go;
use crate::logic::common::*;
use crate::logic::json::*;
use crate::logic::text;
use crate::ui::{gfx::*, node::*, parts::*, theme::th};
use crate::{col, flow, kids, over, row, win};
use std::sync::Arc;
const N: f32 = f32::NAN;

pub fn banners(a: &App) -> Vec<Node> {
    let t = th(); let mut v = vec![];
    if a.rt.ready && a.rt.info.xray.is_none() { v.push(banner(t.orange, "The engine is missing", "V2Link needs Xray to connect. It comes from its official page on GitHub.", btn("Download", B::Filled, |a| a.download("all")))); }
    if let Some(u) = a.rt.update.as_ref().filter(|u| a.st.s("skipVersion") != u.version) { let v2 = u.version.clone(); v.push(banner(t.orange, &format!("V2Link {} is available", u.version), &format!("You have {}. The update installs in a few seconds.", crate::engine::sys::VERSION), kids![btn("Later", B::Gray, move |a| { a.st.put("skipVersion", v2.clone()); a.save(); }), btn("Update", B::Filled, super::settings::install)])); }
    v.extend(super::boost::banner_node(a));
    if a.st.b("firewall.killSwitch") && !a.rt.connected { v.push(banner(t.red, "Kill switch is blocking the internet", "Connect, or turn the kill switch off to browse without the VPN.", btn("Turn off", B::Filled, |_| go(|| crate::app::kill_switch(false))))); }
    if !a.rt.alert.is_empty() { let msg = a.rt.alert.clone(); v.push(Node::new(K::Row, kids![crate::ui::node::text(a.rt.alert.as_str()).px(12.5).lines(8).fg(t.red).share(1.0), mini("copy", "Copy", move |a| a.copy(&msg)), mini("x", "Close", |a| a.rt.alert.clear())]).gap(8.0).al(Al::Start).pad2(12.0, 14.0).rad(13.0).bg(t.card.mix(C(t.red.0 | 0xff00_0000), 0.09)).line(t.red.a(0.3)).mar(0.0, 0.0, 12.0, 0.0)); } v
}
pub fn proto(p: &Value) -> String { if p.s("kind") == "outline" { "outline".into() } else if p.s("protocol") == "shadowsocks" { "ss".into() } else { p.s("protocol").into() } }

pub fn view(a: &App, u: &Ui) -> Node {
    let t = th(); let s = a.s(); let r = &a.rt; let mut body = banners(a); body.push(hero(a, u));
    // ---- traffic ----
    let num = |c: C, name: &str, now: f64, all: f64| col![row![pen(move |p, r, _| p.fill(r, 3.0, c)).size(8.0), crate::ui::node::text(name).px(12.0).fg(t.label2)].gap(7.0), crate::ui::node::text(text::speed(now)).disp().px(25.0).wt(600).lh(1.25), crate::ui::node::text(format!("{} in total", text::bytes(all))).px(11.5).fg(t.label2)].minw(136.0).fix();
    let (vpn, direct) = (r.sum.vpn_up + r.sum.vpn_down, r.sum.direct_up + r.sum.direct_down); let part = if vpn + direct > 0.0 { (vpn / (vpn + direct)) as f32 } else { 0.0 }; let on = r.connected; let sum = if on { r.sum } else { flow::Sum::default() };
    let traffic = card(kids![row![num(t.down, "Download", r.down, sum.down), num(t.up, "Upload", r.up, sum.up)].gap(28.0), chart("traffic", Arc::new(r.hist.clone()), 90, 32.0 * 1024.0, vec![Series { name: "download", c: t.down }, Series { name: "upload", c: t.up }], |v| text::speed(v as f64), 1.0).minh(104.0).grow().top(10.0),
        row![crate::ui::node::text(format!("VPN *{}*", text::bytes(if on { vpn } else { 0.0 }))).rich().px(12.0).fix(), meter("split", if on { part } else { 0.0 }, t.green, 5.0).grow(), crate::ui::node::text(format!("Direct *{}*", text::bytes(if on { direct } else { 0.0 }))).rich().px(12.0).fix()].gap(14.0).fg(t.label2).top(10.0)]).pad4(14.0, 16.0, 12.0, 16.0).minh(246.0);
    // ---- switches ----
    let guard = first(&[&a.rt.guard.mode, "off"]); let route = s.s("routing").to_string(); let cc = s.s("country").to_string();
    let mut quick = kids![switch_item("ban", "Block ads", "Ads and trackers, in every app", "home/ads", s.b("adblock"), |a| a.flip("adblock")), switch_item("lock", "Kill switch", "No internet if the VPN drops", "home/kill", a.st.b("firewall.killSwitch"), |a| { let on = !a.st.b("firewall.killSwitch"); go(move || crate::app::kill_switch(on)); }),
        item("ask", "Ask to connect", "New apps wait for your OK", select("home/guard", [("off", "Off"), ("notify", "Tell me"), ("ask", "Ask me"), ("lock", "Lock")].map(|x| (x.0.into(), x.1.into())).to_vec(), &guard, 104.0, super::firewall::set_mode))];
    quick.push(col![row![crate::ui::node::text("Everything else uses").wt(500).grow(), link("Choose sites", |a| a.go("rules"))].h(40.0), seg_tips("home/route", &[("all", "The VPN", ""), ("bypass-country", "Not my country", ""), ("selected", "Only my list", "")], &route, false, true, set_route)].pad4(0.0, 14.0, 12.0, 14.0));
    if route == "bypass-country" { quick.push({ let mut n = row![titles("Goes direct", &tlds(&cc)), country_select("home/cc", &cc)].gap(12.0).h(48.0).pad2(0.0, 14.0); n.mark = 1; n }); }
    let quick = group(quick);
    // ---- lists ----
    let list = |title: &str, to: &'static str, rows: Vec<Node>, none: &str| { let mut v = kids![row![crate::ui::node::text(title).wt(600).grow(), link("Show all", move |a| a.go(to))].pad4(13.0, 14.0, 4.0, 14.0)]; if rows.is_empty() { v.push(crate::ui::node::text(none).px(12.5).mid().fg(t.label2).pad2(18.0, 16.0)); } else { v.extend(rows); } card(v).minh(120.0) };
    let two = |x: Node, y: Node, u: &Ui| { let w = u.w - if u.w < 960.0 { 58.0 } else { 226.0 }; if w > 700.0 { row![x.share(1.5), y.share(1.0).minw(296.0)].al(Al::Fill).gap(14.0).top(14.0) } else { col![x, y].gap(14.0).top(14.0) } };
    body.push(two(traffic, quick, u)); body.push(two(list("Online right now", "network", super::network::home_online(a), "Nothing is using the internet"), list("Data used today", "network:usage", super::network::home_used(a), "Counted from now on"), u));
    let mut inner = Node::new(K::Col, vec![Node::new(K::Col, body).maxw(1320.0)]).pad4(20.0, 24.0, 24.0, 24.0); inner.s.ring = CENTRED; scroll("page/home", inner).key("page/home")
}
pub fn set_route(a: &mut App, v: &str) { let mut p = json!({ "routing": v }); if v == "bypass-country" && !is_cc(a.s().s("country")) { p.put("country", a.rt.info.region.clone()); } a.patch(p); }
pub fn tlds(cc: &str) -> String { if cc.is_empty() { return "Choose a country".into(); } format!("{} sites and {} addresses", country_tlds(cc).iter().map(|t| format!(".{t}")).collect::<Vec<_>>().join(" "), cc.to_uppercase()) }
pub fn country_select(key: &str, cc: &str) -> Node { let mut l: Vec<(String, String)> = vec![(String::new(), "Choose…".into())]; l.extend(regions().map(|(c, n)| (c, n.to_string()))); select(key, l, cc, 170.0, |a, v| if !v.is_empty() { a.patch(json!({ "country": v })) }) }

fn hero(a: &App, u: &Ui) -> Node {
    let t = th(); let r = &a.rt; let s = a.s(); let on = r.connected && !r.busy; let p = a.active(); let h = (u.h * 0.465).clamp(270.0, 480.0); let size = (u.h * 0.17).clamp(112.0, 152.0); let world = r.world.clone();
    let back = pen(move |p, r, _| {
        p.fill(r, 20.0, t.card); p.ink(r, 20.0, Ink::Round { x: r.cx(), y: r.y + r.h * 0.56, rx: r.w * 0.7, ry: r.h * 0.9, a: t.card2, at: 0.78, b: t.card, c: t.card }); let q = r.inset(1.0);
        if let Some(w) = &world { p.push(q, Cmd::Mask { p: w.clone(), r: q, c: t.label }); }
        p.ink(r, 20.0, Ink::Round { x: r.x, y: r.y, rx: 460.0, ry: 170.0, a: t.card.a(0.86), at: 0.25, b: t.card.a(0.86), c: t.card.a(0.0) }); p.ink(r, 20.0, Ink::Down(t.card.a(0.0), t.card.a(0.82), r.y + r.h * 0.62, r.bottom())); p.line(r, 20.0, 1.0, t.line);
    }).abs(0.0, 0.0, 0.0, 0.0);
    let mode = first(&[&r.mode, s.s("mode")]); let sub = if r.busy { "One moment".to_string() } else if r.paused_until > 0 { format!("The VPN comes back at {}. Click to resume now.", super::clock(r.paused_until)) } else if r.connected { match mode.as_str() { "manual" => format!("Apps you set to SOCKS5 127.0.0.1:{} or HTTP 127.0.0.1:{} use the VPN", s.i("socksPort"), s.i("httpPort")), "tun" => "Every app on this PC uses the VPN".into(), _ => "Browsers and most apps use the VPN".into() } } else if p.is_some() { "Your own address is visible".into() } else { "Add a server to start".into() };
    let state = col![crate::ui::node::text(a.label()).disp().px((14.5 + u.w * 0.012).clamp(25.0, 30.0)).wt(600).lh(1.1).fg(if on { t.green } else { t.label }), crate::ui::node::text(sub).lines(3).fg(t.label2).maxw(340.0)].gap(5.0).maxw(340.0).share(1.0);
    let modes = Node::new(K::Row, vec![seg_tips("home/mode", &[("proxy", "System Proxy", "Browsers and apps that follow Windows' proxy setting use the VPN"), ("tun", "Whole PC", "Every app on this PC uses the VPN, games and Discord too. Needs administrator rights"), ("manual", "Ports Only", "Nothing changes in Windows. You point apps at V2Link's ports yourself")], s.s("mode"), false, false, |a, v| a.set_mode(v))]).bg(t.card.a(0.88)).line(t.line).rad(10.0).fix();
    let back_btn = |n: Node| { let mut n = n; n.s.bg = t.card.mix(C(t.fill.0 | 0xff00_0000), 0.06); n }; let pause = (r.connected || r.paused_until > 0).then(|| back_btn(icon_btn("pause", "Pause the VPN for a while", |a| { if a.rt.paused_until > 0 { return flow::resume(a); } let r = a.at; let mut l = vec![MenuItem::head("Pause the VPN for")]; for (m, n) in [(5, "5 minutes"), (15, "15 minutes"), (60, "1 hour"), (240, "4 hours")] { l.push(MenuItem::new("pause", n, move |a| { if a.st.b("firewall.killSwitch") { a.confirm("The kill switch is on", "While the VPN is paused the kill switch keeps the internet closed. Turn the kill switch off first if you want to browse without the VPN.", "Pause anyway", false, move |_| go(move || flow::pause(m))); } else { go(move || flow::pause(m)); } })); } a.open_menu(r, l, false); })));
    let test = back_btn(if r.testing { over![spinner(15.0)].al(Al::Mid).size(32.0).rad(9.0).bg(t.fill).line(t.line) } else { icon_btn("bolt", "Test the connection", |_| go(|| { flow::test(false); })) }); let top = row![state, grow(), modes, pause, test].al(Al::Start).gap(8.0).abs(20.0, 18.0, 20.0, N);
    let (name, addr) = match &p { None => ("Choose a server".to_string(), "No server selected".to_string()), Some(p) => (p.s("name").into(), if p.b("auto") { match &r.auto_now { Some((n, x)) if r.connected => format!("Now {n} · {x}"), _ => format!("Best of {} servers", p.a("pool").len()) } } else if p.b("none") { "Your own address, with V2Link’s DNS and block lists".into() } else if let Some(x) = &r.stand_in { format!("Doesn’t answer. Using {} until it’s back", x.s("name")) } else { format!("{}:{}", p.s("address"), p.text("port")) }) };
    let kind = p.as_ref().filter(|p| !p.b("none")).map(|p| tag(&proto(p), if p.b("auto") { t.green } else { t.label2 })); let mut ic = row_icon("globe"); if r.connected { ic.s.bg = t.green.a(0.14); ic.s.fg = t.green; }
    let here = row![ic, col![crate::ui::node::text(name).wt(500), crate::ui::node::text(addr).px(12.0).fg(t.label2)].share(1.0), kind, icon("chev").size(14.0).fg(t.label3)].gap(11.0).pad4(8.0, 12.0, 8.0, 9.0).w((u.w * 0.24).clamp(232.0, 340.0)).rad(13.0).bg(t.card.a(0.9)).line(t.line).hover_line(t.line2).tip("Choose a server").on(|a| a.go("servers"));
    let vit = |k: &str, v: String, c: C| col![crate::ui::node::text(k).px(11.5).right().fg(t.label2), crate::ui::node::text(v).disp().px(15.0).wt(600).lh(1.35).right().fg(c)].fix(); let dash = || "—".to_string(); let ping = r.ping.filter(|_| r.connected); let pc = match ping { None => t.label, Some(x) if x < 0 || x >= 1000 => t.red, Some(x) if x < 400 => t.green, _ => t.orange };
    let ip = r.ip.clone(); let veil = s.b("hideIp") && r.connected && !u.over("home/ip"); let mut addr = vit("Address", if !r.connected { dash() } else if ip.is_empty() { "…".into() } else if veil { "• • • • • •".into() } else { ip.clone() }, t.label).key("home/ip"); if !ip.is_empty() { addr = addr.tip("Copy the address").on(move |a| a.copy(&ip)); }
    let vitals = row![addr, vit("Location", if !r.connected { dash() } else if r.loc.is_empty() { "…".into() } else { region(&r.loc) }, t.label), vit("Ping", match ping { None => dash(), Some(x) if x < 0 => "Failed".into(), Some(x) => format!("{x} ms") }, pc), vit("Time", if r.connected { text::duration(now() - r.since) } else { dash() }, t.label).minw(46.0)].gap(20.0);
    let bottom = row![here, grow(), vitals].al(Al::End).gap(16.0).abs(20.0, N, 20.0, 16.0);
    let word = if r.busy { if r.connected { "Working" } else { "Connecting" } } else if r.paused_until > 0 { "Resume" } else if r.connected { "Disconnect" } else if a.needs_server() { "Add a server" } else { "Connect" };
    let power = power(size, on, r.busy, word).key("power").on(flow::click); let mid = pen(|_, _, _| {}).abs(0.0, 0.0, 0.0, 0.0); let _ = mid; let mut n = over![back, col![power].al(Al::Mid).abs(0.0, h * 0.56 - size / 2.0, 0.0, N), top, bottom].h(h).rad(20.0); n.s.clip = true; n
}
fn power(size: f32, on: bool, busy: bool, word: &'static str) -> Node {
    pen(move |p, r, s| {
        let t = th(); let k = p.tween(s.id, 20, if s.down { 0.965 } else if s.hover { 1.03 } else { 1.0 }, -260.0); let g = p.tween(s.id, 21, if on { 1.0 } else { 0.0 }, 420.0); let d = size * k; let c = R::new(r.cx() - d / 2.0, r.cy() - d / 2.0, d, d); let ring = |e: f32| R::new(c.x - e, c.y - e, c.w + 2.0 * e, c.h + 2.0 * e); let rad = |e: f32| d / 2.0 + e;
        let glow = rad(52.0); p.ink(ring(52.0), glow, Ink::Round { x: c.cx(), y: c.cy() + 8.0, rx: glow, ry: glow, a: t.green.mix(C::rgb(0), 1.0 - g).a(0.34), at: 0.62, b: t.green.mix(C::rgb(0), 1.0 - g).a(0.2 + 0.1 * g), c: C::rgba(0, 0) });
        p.fill(ring(11.0), rad(11.0), t.line2.mix(t.green.a(0.78), g)); p.fill(ring(9.0), rad(9.0), t.card); let q = |a: C, b: C| a.mix(b, g); p.ink(c, rad(0.0), Ink::Round { x: c.cx(), y: c.y + d * 0.18, rx: d * 0.78, ry: d * 0.78, a: q(t.card3, C::rgb(0x62edb5)), at: 0.62, b: q(t.card.mix(t.card3, 0.2), C::rgb(0x2dc489)), c: q(t.card, C::rgb(0x1fa371)) }); p.line(c, rad(0.0), 1.0, t.line2.mix(C::rgba(0xffffff, 60), g));
        if busy { let a = p.turn(900.0) * std::f32::consts::TAU; p.arc(c.cx(), c.cy(), rad(10.0), a, a + 2.4, 2.2, t.green); } let ink = t.label.mix(C::rgb(0x05170f), g); let i = d * 0.28; p.icon("power", R::new(c.cx() - i / 2.0, c.cy() - i / 2.0 - 9.0 * k, i, i), ink); p.say(word, 12.0, 600, F::Text, c.cx(), c.cy() + i / 2.0 + 5.0, 1, ink);
    }).size(size).rad(size / 2.0)
}
#[allow(dead_code)] fn _w() { win::redraw(); }
