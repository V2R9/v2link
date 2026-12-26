//! The program: what it knows, what is true right now, and what the window shows of it.
use crate::engine::sys::{self, go};
use crate::engine::timer::later;
use crate::engine::{core, dns, sysproxy};
use crate::logic::common::*;
use crate::logic::config::{Dialer, Opts};
use crate::logic::json::*;
use crate::ui::{gfx::*, node::*, parts::*, theme};
use crate::{col, flow, kids, over, pages, row, tray, win};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// what V2Link was started with, and what is installed
#[derive(Default)]
pub struct Info { pub admin: bool, pub xray: Option<String>, pub wintun: bool, pub geoip: bool, pub geosite: bool, pub geo_date: String, pub region: String, pub args: Vec<String>, pub kill: bool, pub autostart: String, pub shortcut: bool, pub loop_name: String, pub links: bool, pub browsers: bool }
#[derive(Default)]
pub struct Rt {
    pub info: Info, pub ready: bool, pub connected: bool, pub busy: bool, pub testing: bool, pub since: i64, pub mode: String, pub pid: u32, pub paused_until: i64, pub alert: String, pub why: String,
    pub ip: String, pub loc: String, pub ping: Option<i64>, pub server_ips: HashSet<String>, pub up: f64, pub down: f64, pub last: Option<(flow::Sum, std::time::Instant)>, pub sum: flow::Sum, pub hist: Vec<[Option<f32>; 2]>,
    pub run_cfg: Option<Value>, pub run_dns: String, pub run_id: String, pub run_key: String, pub road_key: String, pub names: HashMap<String, String>, pub gen: u32, pub host_ips: HashMap<String, String>, pub pins: HashMap<String, String>, pub dns_vpn: String, pub dns_vpn_key: String, pub stand_in: Option<Value>,
    pub conn_pool: Option<Vec<Value>>, pub udp_pool: Vec<Value>, pub auto_names: Option<Vec<String>>, pub auto_now: Option<(String, String)>, pub auto_pick: Option<String>, pub voice_pick: Option<String>, pub bench_at: i64, pub card_tries: Vec<i64>, pub lan_running: bool,
    /// a download: what, and how far
    pub load: Option<(String, f64)>, pub update: Option<crate::engine::setup::Update>, pub updating: bool, pub upd_note: String, pub flash: String, pub log: String, pub log_still: bool,
    pub bench: crate::measure::Bench, pub tuning: bool, /** a game is running */ pub playing: bool, pub voice_now: String, pub tools: pages::tools::Tools, pub links: crate::boost::Links, pub games: pages::games::Games, pub perf: pages::perf::Perf, pub party: pages::lan::Party,
    pub guard: crate::engine::guard::View, pub fw_info: String, pub fw_log: Vec<crate::engine::guard::Seen>, pub ask_who: HashMap<String, String>, pub dns_res: HashMap<String, dns::Ans>, pub sys_dns: Vec<dns::Adapter>,
    pub spin: HashSet<&'static str>, pub icons: HashMap<String, Option<Arc<Pixels>>>, pub world: Option<Arc<Pixels>>,
}
pub struct Sheet { pub key: &'static str, pub title: String, pub done: Option<(String, H)>, pub body: Arc<dyn Fn(&App, &Ui) -> Vec<Node> + Send + Sync>, pub w: f32 }
pub struct App { pub st: Value, pub rt: Rt, pub at: R, pub page: String, pub tabs: HashMap<&'static str, String>, pub menu: Option<Menu>, pub dialog: Option<Dialog>, pub sheet: Option<Sheet>, pub toast: Option<Toast>, pub palette: Option<usize>, pub f: HashMap<String, String>, pub draft: Value, pub net: pages::network::Net }

static APP: Mutex<Option<App>> = Mutex::new(None);
fn hold() -> std::sync::MutexGuard<'static, Option<App>> { let g = APP.lock().unwrap_or_else(|e| e.into_inner()); if g.is_none() { panic!("not started") } g }
fn lock<T>(f: impl FnOnce(&mut App) -> T) -> T { let mut g = hold(); match &mut *g { Some(a) => f(a), None => unreachable!() } }
/// the one place where the program's state is touched, from any thread; the window is drawn again afterwards
pub fn with<T>(f: impl FnOnce(&mut App) -> T) -> T { let r = lock(f); win::redraw(); r }
/// only looks: nothing is drawn again
pub fn look<T>(f: impl FnOnce(&mut App) -> T) -> T { lock(f) }
pub fn view(u: &Ui) -> Node { lock(|a| a.view(u)) }
pub fn view_ask(u: &Ui) -> Node { lock(|a| pages::firewall::ask_view(a, u)) }

pub enum Ev { CoreExit(String), CardLost, Open(String), Resume }
pub fn event(e: Ev) {
    match e {
        Ev::CoreExit(t) => { with(|a| { a.rt.connected = false; a.rt.since = 0; a.rt.run_cfg = None; a.alert(&format!("The engine stopped unexpectedly:\n{t}")); }); tray::update(); tray::notify("V2Link disconnected", "The engine stopped unexpectedly. Open V2Link for details.", true); }
        Ev::CardLost => go(flow::card_lost), Ev::Open(l) => { open_window(); with(|a| pages::servers::open_link(a, &l)); } Ev::Resume => { if look(|a| a.rt.connected) { later("resume", 2500, || with(|a| flow::reconnect_soon(a))); } }
    }
}
fn state_file() -> std::path::PathBuf { sys::paths().data.join("state.json") }
pub fn start() {
    let raw: Value = std::fs::read_to_string(state_file()).ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()).unwrap_or(json!({}));
    let mut st = json!({ "profiles": [], "subs": [], "activeId": null, "latency": {}, "sort": "manual" }); if raw.is_object() { merge(&mut st, raw); } let s = normalize_settings(st.at("settings")); st.put("settings", s); let f = normalize_firewall(st.at("firewall")); st.put("firewall", f); st.list("profiles"); st.list("subs"); if !st.at("latency").is_object() { st.put("latency", json!({})); }
    let args: Vec<String> = std::env::args().skip(1).collect(); let mut a = App { st, rt: Rt::default(), at: R::default(), page: "home".into(), tabs: HashMap::new(), menu: None, dialog: None, sheet: None, toast: None, palette: None, f: HashMap::new(), draft: Value::Null, net: Default::default() };
    a.rt.info.admin = sys::is_admin(); a.rt.info.args = args; a.rt.info.region = region_of_windows(); a.rt.world = world(); a.look_changed(); *APP.lock().unwrap() = Some(a);
}
/// "Country or region" in Windows' settings
fn region_of_windows() -> String { let mut b = [0u16; 8]; let n = unsafe { windows::Win32::Globalization::GetUserDefaultGeoName(&mut b) }; let t = sys::from_wide(&b); if n > 0 && is_cc(&t) { t.to_lowercase() } else { String::new() } }
/// the faint map behind the big button: only how strong each point is
fn world() -> Option<Arc<Pixels>> { let b = include_bytes!("../assets/world.bin"); let (w, h) = (u16::from_le_bytes([b[0], b[1]]) as u32, u16::from_le_bytes([b[2], b[3]]) as u32); miniz_oxide::inflate::decompress_to_vec(&b[4..]).ok().map(|d| Arc::new(Pixels { w, h, d })) }

/// (worker) after the window is there
pub fn begin() {
    use crate::engine::{instance, setup}; go(instance::serve); setup::unpack(); setup::tidy(); begin_info(); let (hot, br, first) = look(|a| (a.s().b("hotkey"), a.s().b("browserHost"), crate::engine::setup::link_of(&a.rt.info.args)));
    win::post(move |_| { if !tray::hotkey(hot) { later("", 1, || with(|a| a.toast("Ctrl+Alt+V is used by another app", 2))); } }); go(move || { setup::set_browsers(br); setup::set_links(&setup::OWN, true); setup::follow_shortcuts(); setup::follow_autostart(); let (a1, a2, a3, a4) = (setup::autostart(), setup::has_desktop(), setup::opens("vless"), setup::browsers()); with(|a| { let i = &mut a.rt.info; i.autostart = a1.into(); i.shortcut = a2; i.links = a3; i.browsers = a4; }); });
    if let Some(l) = first { event(Ev::Open(l)); }
    engines();
    let (go_on, resume) = with(|a| { let r = a.st.b("resumeAfterRestart"); if r { a.st.put("resumeAfterRestart", false); a.save(); } (a.active().is_some() && (r || a.s().b("autoConnect")), r) }); let _ = resume; if go_on { flow::connect(); }
    crate::engine::timer::every("updates", 15_000, || { if look(|a| a.s().b("autoCheckUpdate") && now() - a.st.i("updateCheckedAt") > 20 * 3_600_000) { pages::settings::check(false); } 3_600_000 });
    crate::engine::timer::every("subs", 8000, || { let due = look(|a| { let every = a.st.a("subs").iter().map(|s| s.i("interval")).map(|i| if i == 0 { 12 } else { i }).min().unwrap_or(24).clamp(1, 24); a.s().b("autoUpdate") && !a.st.a("subs").is_empty() && now() - a.st.i("subsCheckedAt") > every * 3_600_000 }); if due { pages::servers::update(None); } 30 * 60_000 });
}
/// what goes on in the background: countries, counting, who may go online
fn engines() {
    use crate::engine::{datause, firewall as wall, geoip, guard, traffic}; let ports = look(|a| { let s = a.s(); let p = [s.i("socksPort"), s.i("httpPort"), if a.rt.lan_running { 10820 } else { 0 }]; let ks = wall::kill_on(); if a.st.b("firewall.killSwitch") != ks { a.st.put("firewall.killSwitch", ks); a.save(); } p }); traffic::own_ports(&ports); go(geoip::prepare); crate::watch::start(); crate::boost::start(); go(|| { crate::engine::games::recover(); crate::engine::tweaks::reapply(); }); look(|a| pages::games::send(a)); later("games", 5000, || with(pages::games::scan)); pages::tools::watch_networks(); guard::init(); datause::start(); go(pages::lan::begin); go(move || { let _ = guard::set(&json!({ "ports": [ports[0], ports[1]], "tun": ["172.19.0.1", "fdfe:dcba:9876::1"] })); });
    go(|| { let (admin, any, ks) = look(|a| (a.rt.info.admin, ["ips", "apps", "ports"].iter().any(|k| !a.st.a(&format!("firewall.{k}")).is_empty()), a.st.b("firewall.killSwitch"))); let _ = ks; if admin && (any || !wall::list().is_empty()) { if let Err(e) = pages::firewall::sync_now() { sys::log(format!("[Firewall] {e}")); } } with(pages::network::block_next); });
}
/// (any thread) decisions or questions changed
pub fn guard_news() { let v = crate::engine::guard::view(); let open = v.waiting.iter().any(|w| w.muted < now()); with(|a| { a.rt.guard = v; }); if win::asking() { if open { ask_details() } else { win::ask(false) } } }
/// (any thread) a program waits for an answer
pub fn guard_asks() { guard_news(); if !look(|a| a.rt.guard.popup) { return; } if full_screen() { later("ask", 5000, || if look(|a| a.rt.guard.waiting.iter().any(|w| w.muted < now())) { guard_asks() }); return; } ask_details(); win::ask(true); }
fn ask_details() { let Some(p) = look(|a| a.rt.guard.waiting.iter().find(|w| w.muted < now()).map(|w| w.path.clone()).filter(|p| !a.rt.ask_who.contains_key(p))) else { return }; go(move || { let s = crate::engine::signed::of(&p); with(|a| { a.rt.ask_who.insert(p, s); }); }); }
/// a game or a presentation fills the screen: questions wait until it doesn’t
fn full_screen() -> bool { unsafe { matches!(windows::Win32::UI::Shell::SHQueryUserNotificationState(), Ok(s) if s.0 == 3 || s.0 == 4) } }
/// what is installed
fn begin_info() {
    let d = sys::core_dir(); let has = |f: &str| d.join(f).exists(); let v = core::version(); let date = std::fs::metadata(d.join("geosite.dat")).and_then(|m| m.modified()).ok().map(|t| t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)).unwrap_or(0);
    with(|a| { let i = &mut a.rt.info; i.xray = v; i.wintun = has("wintun.dll"); i.geoip = has("geoip.dat"); i.geosite = has("geosite.dat"); i.geo_date = pages::day(date); i.loop_name = crate::engine::links::cards().into_iter().find(|c| c.kind == 24).map_or(String::new(), |c| c.name); a.rt.ready = true; });
}
/// (worker) once a second
pub fn beat() -> u64 { let (on, hidden) = look(|a| (a.rt.connected, false)); let see = win::shown(); let _ = hidden; if on { flow::poll(); } pages::network::beat(see); if see { pages::lan::beat(); } if see { 1000 } else { 3000 } }

impl App {
    pub fn s(&self) -> &Value { self.st.at("settings") }
    pub fn profiles(&self) -> &[Value] { self.st.a("profiles") }
    pub fn profile(&self, id: &str) -> Option<&Value> { if id.is_empty() { None } else { self.profiles().iter().find(|p| p.s("id") == id) } }
    pub fn val(&self, k: &str) -> &str { self.f.get(k).map_or("", |s| s.as_str()) }
    pub fn set_val(&mut self, k: &str, v: &str) { self.f.insert(k.into(), v.into()); }
    /// a field whose text the program keeps
    pub fn field(&self, k: &'static str, hint: &str) -> Node { field(k, self.val(k), hint, move |a, s| a.set_val(k, s)) }
    pub fn save(&mut self) { later("save", 250, || { let t = look(|a| a.st.to_string()); if let Err(e) = sys::write_atomic(&state_file(), &t) { with(|a| a.toast(&format!("Could not save: {e}"), 2)); } }); }
    pub fn save_now(&mut self) { crate::engine::timer::cancel("save"); let _ = sys::write_atomic(&state_file(), &self.st.to_string()); }
    /// changes settings; the running engine follows when it concerns it
    pub fn patch(&mut self, v: Value) { let m = flow::matters(&v); merge(self.st.slot("settings"), v); self.save(); if m { flow::reconnect_soon(self); } }
    pub fn flip(&mut self, k: &str) { let v = !self.s().b(k); self.patch(json!({ k: v })); }

    // ---------- which server ----------
    pub fn auto_pool(&self) -> Vec<&Value> {
        let from = first(&[self.s().s("autoPool"), "all"]); let lat = |p: &Value| match self.st.at("latency").get(p.s("id")).and_then(number) { None => 5000.0, Some(v) if v < 0.0 => 9e9, Some(v) => v };
        let mut l: Vec<&Value> = self.profiles().iter().filter(|p| !flow::is_notice(p) && match from.as_str() { "all" => true, "mine" => !p.b("subId"), f => p.s("subId") == f }).collect(); l.sort_by(|a, b| lat(a).total_cmp(&lat(b))); l.truncate(24); l
    }
    pub fn active(&self) -> Option<Value> {
        match self.st.s("activeId") { "direct" => Some(json!({ "id": "direct", "name": "No VPN", "protocol": "none", "none": true, "address": "", "port": "" })), "auto" => if self.profiles().is_empty() { None } else { Some(json!({ "id": "auto", "name": "Auto · Best server", "protocol": "auto", "auto": true, "pool": self.auto_pool(), "address": "", "port": "" })) }, id => self.profile(id).cloned() }
    }
    pub fn active_name(&self) -> String { match self.st.s("activeId") { "direct" => "No VPN".into(), "auto" => "Auto · Best server".into(), id => self.profile(id).map_or(String::new(), |p| p.s("name").into()) } }
    pub fn needs_server(&self) -> bool { self.profiles().is_empty() && self.st.s("activeId") != "direct" }
    /// the server that carries the traffic: the chosen one, or the one that stands in for it while it doesn’t answer
    pub fn running(&self, p: &Value) -> Value { match &self.rt.stand_in { Some(x) if !p.b("auto") && !p.b("none") => x.clone(), _ => p.clone() } }
    pub fn select(&mut self, id: &str) { if self.st.s("activeId") == id { return; } self.st.put("activeId", id); self.rt.stand_in = None; self.save(); tray::update(); flow::reconnect_soon(self); }
    pub fn udp_profiles(&self) -> Vec<Value> { match self.s().s("udpServer") { "" | "direct" => vec![], "auto" => self.auto_pool().into_iter().take(12).cloned().collect(), id => self.profile(id).cloned().into_iter().collect() } }
    pub fn dns_key(&self) -> String { ["dnsRemote", "dnsDirect", "dnsViaVpn", "dnsEncrypted", "dnsIpv6", "dnsHosts", "dnsCustom"].iter().map(|k| self.s().at(k).to_string()).collect::<Vec<_>>().join("|") }
    pub fn options(&self) -> Opts { Opts { host_ips: self.rt.host_ips.clone(), pins: self.rt.pins.clone(), udp_pool: self.rt.udp_pool.clone(), lan_socks: if self.rt.lan_running { 10820 } else { 0 }, loop_name: self.rt.info.loop_name.clone(), dns_vpn: self.rt.dns_vpn.clone(), links: self.dialer() } }
    fn dialer(&self) -> Option<Dialer> { crate::boost::dialer(self) }
    pub fn main_link(&self) -> String { crate::boost::main_id(self) }
    pub fn api_port(&self) -> i64 { let m = self.s().i("metricsPort"); (if m == 0 { 10813 } else { m }) + 1 }
    /// V2Link's own test ports: (always through the VPN, never); 0 while not connected
    pub fn probe_ports(&self) -> (i64, i64) { let b = self.s().i("probePort"); let b = if b == 0 { 10816 } else { b }; if self.rt.connected { (b, b + 1) } else { (0, 0) } }
    /// for downloads by V2Link itself
    pub fn own_proxy(&self) -> i64 { if self.rt.connected && self.s().s("mode") != "tun" { self.s().i("httpPort") } else { 0 } }
    pub fn set_mode(&mut self, m: &str) {
        if self.s().s("mode") == m { return; } if m == "tun" && !self.rt.info.admin { return self.confirm("Whole PC mode needs administrator rights", "V2Link restarts as administrator and switches over.", "Restart", false, |a| { a.st.put("settings.mode", "tun"); let on = a.rt.connected; a.elevate(on); }); } self.patch(json!({ "mode": m })); tray::update();
    }

    // ---------- the window ----------
    pub fn go(&mut self, to: &str) { let (p, t) = to.split_once(':').unwrap_or((to, "")); if self.page != p { pages::leave(self); self.page = p.into(); } self.menu = None; pages::enter(self, t); }
    pub fn tab(&self, page: &'static str, first: &'static str) -> String { self.tabs.get(page).cloned().unwrap_or(first.into()) }
    /// kind: 1 good, 2 bad
    pub fn toast(&mut self, t: &str, kind: u8) { self.toast = Some(Toast { text: t.into(), kind, until: 0.0 }); later("toast", 2600 + 25 * t.chars().count() as u64, || with(|a| a.toast = None)); }
    pub fn alert(&mut self, t: &str) { self.rt.alert = t.into(); self.go("home"); }
    pub fn confirm(&mut self, title: &str, text: &str, yes: &str, danger: bool, f: impl Fn(&mut App) + Send + Sync + 'static) { self.dialog = Some(Dialog { title: title.into(), text: text.into(), yes: yes.into(), no: "Cancel".into(), danger, f: Some(Arc::new(f)), other: None }); }
    pub fn open_menu(&mut self, r: R, items: Vec<MenuItem>, same: bool) { self.menu = Some(Menu { r, items, at: -1, same }); }
    pub fn open_sheet(&mut self, key: &'static str, title: &str, done: Option<(&str, H)>, body: impl Fn(&App, &Ui) -> Vec<Node> + Send + Sync + 'static) { self.menu = None; self.sheet = Some(Sheet { key, title: title.into(), done: done.map(|d| (d.0.to_string(), d.1)), body: Arc::new(body), w: 560.0 }); }
    /// a few questions; ok gets the answers and says whether that was fine
    pub fn ask_form(&mut self, title: &str, fields: &[(&'static str, &'static str, &'static str)], hint: &str, yes: &str, ok: impl Fn(&mut App, &[String]) -> bool + Send + Sync + 'static) {
        let l: Arc<Vec<(&'static str, &'static str, &'static str)>> = Arc::new(fields.to_vec()); for f in l.iter() { let first = f.2.split('|').next().unwrap().to_string(); self.f.insert(format!("ask/{}", f.0), if f.2.contains('|') { first } else { String::new() }); } let (l2, hint) = (l.clone(), hint.to_string());
        let done: H = Arc::new(move |a: &mut App| { let v: Vec<String> = l2.iter().map(|f| a.val(&format!("ask/{}", f.0)).trim().to_string()).collect(); if ok(a, &v) { a.sheet = None; } }); let enter = done.clone();
        self.open_sheet("ask", title, Some((yes, done)), move |a, _| { let rows = l.iter().map(|(k, label, h)| { let key = format!("ask/{k}"); let v = a.val(&key).to_string(); let k2 = key.clone(); let e = enter.clone(); let end = if h.contains('|') { select(&key, h.split('|').map(|o| (o.to_string(), o.to_string())).collect(), &v, 200.0, move |a, s| a.set_val(&k2, s)) } else { bare(&key, &v, h, move |a, s| a.set_val(&k2, s)).enter(move |a| e(a)) }; form_row(label, end) }).collect(); kids![group(rows), (!hint.is_empty()).then(|| foot(&hint))] }); win::focus(&format!("ask/{}", fields[0].0));
    }
    pub fn copy(&mut self, t: &str) { win::copy(t); self.toast("Copied", 1); }
    pub fn edit_menu(&mut self) { let r = self.at; self.open_menu(r, vec![MenuItem::new("cut", "Cut", |_| win::edit_key(0x58)).note("Ctrl+X"), MenuItem::new("copy", "Copy", |_| win::edit_key(0x43)).note("Ctrl+C"), MenuItem::new("clip", "Paste", |_| win::edit_key(0x56)).note("Ctrl+V"), MenuItem::new("", "Select all", |_| win::edit_key(0x41)).note("Ctrl+A").cut()], false); }
    pub fn key(&mut self, vk: i32, ctrl: bool, _shift: bool) {
        if pages::palette::key(self, vk) { return; }
        if let Some(m) = &mut self.menu { let ok: Vec<i32> = m.items.iter().enumerate().filter(|(_, i)| !i.head && !i.off).map(|(n, _)| n as i32).collect(); match vk { 0x26 | 0x28 if !ok.is_empty() => { let i = ok.iter().position(|x| *x == m.at); let n = ok.len(); m.at = ok[match i { None => if vk == 0x28 { 0 } else { n - 1 }, Some(i) => if vk == 0x28 { (i + 1) % n } else { (i + n - 1) % n } }]; return; } 0x0D | 0x20 if m.at >= 0 => { let f = m.items[m.at as usize].f.clone(); self.menu = None; if let Some(f) = f { f(self); } return; } _ => {} } }
        match vk { 0x1B => { if self.menu.take().is_some() || self.dialog.take().is_some() || self.sheet.take().is_some() { } } 0x0D => { if let Some(d) = self.dialog.take() { if let Some(f) = d.f { f(self); } } } 0x4B if ctrl => pages::palette::open(self), 0x74 => pages::enter(self, ""), _ => {} }
    }
    pub fn sized(&mut self, hidden: bool) { if hidden && self.s().at("minimizeToTray") != &Value::Bool(false) { later("", 1, hide_window); } }
    pub fn focused(&mut self, on: bool) { if !on { self.menu = None; } }
    pub fn closing(&mut self) { if self.s().b("closeToTray") { later("", 1, hide_window); } else { quit(); } }
    /// follows the theme that is set
    pub fn look_changed(&mut self) { let t = self.s().s("theme"); let dark = t == "dark" || t != "light" && sys::reg_num(sys::HKCU, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0); let acc = self.s().s("accent").to_string(); let still = self.s().s("motion") == "off"; win::look(dark, &acc, still); }
    pub fn elevate(&mut self, resume: bool) { self.st.put("resumeAfterRestart", resume); self.save_now(); go(|| { if sys::open(&sys::s(&sys::paths().exe), "--restart", "runas") { quit(); } }); }
    pub fn download(&mut self, what: &'static str) {
        if self.rt.load.is_some() { return; } if what == "xray" && self.rt.connected && self.dialog.is_none() { return self.confirm("Disconnect to update?", "The engine must be stopped to replace it. V2Link downloads it, then connects again.", "Update", false, |a| a.fetch_core("xray")); } self.fetch_core(what);
    }
    fn fetch_core(&mut self, what: &'static str) {
        self.rt.load = Some(("Starting…".into(), -1.0)); self.go("settings:core"); let on = self.rt.connected; go(move || {
            if what == "xray" && on { flow::disconnect(true); } let port = look(|a| a.own_proxy()); let r = crate::engine::setup::download(what, port, |n, p| with(|a| a.rt.load = Some((n.to_string(), p)))); begin_info(); with(|a| { a.rt.load = None; match r { Ok(()) => { a.toast("Download complete", 1); if what == "geo" { flow::reconnect_soon(a); } } Err(e) => a.toast(&format!("Download failed: {e}"), 2) } }); if what == "xray" && on { flow::connect(); }
        });
    }
    pub fn open_add(&mut self) { pages::servers::open_add(self); }

    fn view(&self, u: &Ui) -> Node {
        let t = theme::th(); let body = row![self.side(u), Node::new(K::Over, vec![pages::view(self, u)]).share(1.0)].al(Al::Fill);
        let sheet = self.sheet.as_ref().map(|s| { let done = s.done.as_ref().map(|(l, f)| { let f = f.clone(); small(l, B::Filled, move |a| f(a)) }); let mut b = scroll(&format!("sheet/{}", s.key), Node::new(K::Col, (s.body)(self, u)).pad4(2.0, 18.0, 18.0, 18.0)); b.s.maxh = (u.h - 48.0).min(760.0) - 58.0; b.s.grow = 0.0;
            float(s.key, col![row![row![link_plain("Cancel", |a| a.sheet = None), grow()].share(1.0), text(s.title.as_str()).disp().px(15.5).wt(600).fix(), row![grow(), done].share(1.0)].h(56.0).pad2(0.0, 18.0), b].w(s.w.min(u.w - 48.0)), 18.0) });
        let toast = self.toast.as_ref().map(|x| Node::new(K::Col, vec![grow(), toast(x).own(Al::Mid)]).pad4(0.0, 0.0, 26.0, 0.0).key(&x.text).appear(180.0)); let _ = t;
        over![body, sheet, self.dialog.as_ref().map(dialog), pages::palette::view(self, u), self.menu.as_ref().map(|m| menu(m, u)), toast]
    }
    fn side(&self, u: &Ui) -> Node {
        let t = theme::th(); let fold = u.w < 960.0; let n = |x: usize| if x == 0 { String::new() } else { x.to_string() }; let line = |s: &str| (s.to_string(), t.label3, false);
        let games = if !self.rt.games.playing.is_empty() { ("on".to_string(), t.green, false) } else { line(&n(self.rt.games.list.len())) }; let party = { let (s, hot) = pages::lan::badge(self); let c = if hot { t.orange } else if s == "on" { t.green } else { t.label3 }; (s, c, hot) }; let boost = if crate::boost::weak(self, "on") { ("weak".to_string(), t.orange, true) } else { line(&if self.rt.links.list.len() > 1 { self.rt.links.list.len().to_string() } else { String::new() }) }; let wait = self.rt.guard.waiting.iter().filter(|w| w.muted < now()).count(); let live = !matches!(self.rt.guard.mode.as_str(), "" | "off") || self.st.b("firewall.killSwitch"); let fw = if wait > 0 { (wait.to_string(), t.orange, true) } else if live { ("on".to_string(), t.green, false) } else { line("") };
        let nav: [(&str, &str, &'static str, (String, C, bool)); 16] = [("home", "Home", "home", line("")), ("", "VPN", "", line("")), ("servers", "Servers", "globe", line(&n(self.profiles().len()))), ("rules", "Routing", "route", line(&n(self.s().a("rules").len()))), ("dns", "DNS", "dns", line("")), ("", "Internet", "", line("")), ("boost", "Internet Boost", "bolt", boost), ("firewall", "Firewall", "shield", fw), ("network", "Activity", "wave", line(&n(self.net.online))),
            ("", "Play", "", line("")), ("games", "Games", "pad", games), ("lan", "LAN Party", "party", party), ("", "PC", "", line("")), ("perf", "Performance", "gauge", line("")), ("tools", "Tools", "tools", line("")), ("settings", "Settings", "gear", line(""))];
        let page = if self.page == "logs" { "settings" } else { &self.page }; let short = u.h < 776.0; let (rh, gh) = if short { (30.0, if fold { 13.0 } else { 23.0 }) } else { (34.0, if fold { 20.0 } else { 30.0 }) }; let (mut y, mut at) = (0.0, 0.0); let mut l = vec![];
        for (id, label, ic, (more, c, hot)) in nav { if id.is_empty() { l.push(if fold { Node::new(K::Col, vec![grow(), sep(8.0).mar(0.0, 8.0, 0.0, 8.0), grow()]).h(gh) } else { text(label).px(11.0).wt(500).fg(t.label3).pad4(if short { 7.0 } else { 12.0 }, 10.0, 0.0, 10.0).h(gh) }); y += gh + 1.0; continue; } let on = id == page; if on { at = y; } y += rh + 1.0; let go = id.to_string();
            let mut b = row![icon(ic).size(18.0), (!fold).then(|| text(label).wt(500).grow()), (!fold && !more.is_empty()).then(|| if hot { pill(&more, c) } else { text(more.as_str()).px(11.0).fg(c).fix() })].gap(11.0).h(rh).pad2(0.0, 10.0).rad(9.0).fg(if on { t.label } else { t.label2 }).hover_fg(t.label).key(&format!("nav/{id}")).on(move |a| a.go(&go)); if fold { b = b.tip(label); } l.push(b); }
        let mark = pen(move |p, r, s| { let y = p.tween(s.id, 11, at, -330.0); let b = R::new(r.x, r.y + y, r.w, rh); p.fill(b, 9.0, if t.dark { t.card2 } else { t.card }); p.line(b, 9.0, 1.0, t.line); p.fill(R::new(b.x - 1.0, b.y + (rh - 16.0) / 2.0, 3.0, 16.0), 1.5, t.accent); }).abs(0.0, 0.0, 0.0, 0.0).key("nav-mark");
        let mut nav = Node::new(K::Col, l).gap(1.0); nav.kids.insert(0, mark); let on = self.rt.connected && !self.rt.busy; let dotc = if self.rt.busy { t.orange } else if on { t.green } else { t.label3 };
        let sub = if self.rt.connected { format!("↓ {}  ↑ {}", crate::logic::text::speed(self.rt.down), crate::logic::text::speed(self.rt.up)) } else { first(&[&self.active_name(), "No server"]) };
        let foot = row![dot(dotc, on), (!fold).then(|| col![text(self.label()).px(12.5).wt(600).lh(1.3), text(sub).px(11.0).lh(1.3).fg(t.label2)].share(1.0))].gap(11.0).h(50.0).pad4(0.0, 11.0, 0.0, 14.0).rad(11.0).bg(t.card).line(t.line).hover_line(t.line2).key("side-status").on(|a| a.go("home"));
        let w = if fold { 58.0 } else { 226.0 }; let find = row![icon("search").size(16.0), (!fold).then(|| text("Search").px(12.5).grow()), (!fold).then(|| text("Ctrl K").px(10.5).wt(500).fix().pad2(1.0, 5.0).rad(5.0).line(t.line2))].gap(9.0).h(34.0).pad2(0.0, 10.0).rad(10.0).bg(t.card).line(t.line).fg(t.label2).hover_line(t.line2).hover_fg(t.label).tip("Search pages, settings and servers").on(pages::palette::open);
        let brand = row![logo(28.0), (!fold).then(|| text("V2Link").disp().px(18.0).wt(600).fix())].gap(10.0).pad4(0.0, 5.0, 14.0, 5.0);
        let mut n = col![brand, find, space(8.0), scroll("nav", nav), space(8.0), foot].pad4(16.0, 10.0, 10.0, 10.0).w(w).bg(t.bg2); n.kids.push(Node::new(K::Col, vec![]).w(1.0).bg(t.line).abs(w - 1.0, 0.0, f32::NAN, 0.0)); n
    }
    pub fn label(&self) -> &'static str { let r = &self.rt; if r.busy { if r.connected { "Working…" } else { "Connecting…" } } else if r.paused_until > 0 { "Paused" } else if r.connected { "Connected" } else { "Not connected" } }
}
/// the logo: a V of two strokes in a plate
pub fn logo(size: f32) -> Node { pen(move |p, r, _| { let t = theme::th(); let k = r.w / 28.0; p.fill(r, 7.0 * k, t.card3); p.line(r, 7.0 * k, 1.0, t.line2); let at = |x: f32, y: f32| (r.x + x * k, r.y + y * k); p.path(vec![at(7.0, 8.0), at(13.2, 20.0)], t.label, 3.6 * k, false, None, false); p.path(vec![at(21.0, 8.0), at(14.8, 20.0)], t.label2, 3.6 * k, false, None, false); }).size(size) }
pub fn link_plain(l: &str, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { row![text(l).px(12.5).wt(500).fix()].fix().pad2(4.0, 6.0).rad(7.0).fg(theme::th().label2).hover_fg(theme::th().label).hover(theme::th().fill).on(f) }
/// a label, and a field without a frame that ends on the right
pub fn form_row(label: &str, end: Node) -> Node { let mut n = row![text(label).fix(), if end.s.w.is_nan() { end.grow() } else { row![grow(), end].grow() }].gap(12.0).h(44.0).pad2(0.0, 14.0); n.mark = 1; n }
pub fn bare(key: &str, v: &str, hint: &str, f: impl Fn(&mut App, &str) + Send + Sync + 'static) -> Node { let mut n = field(key, v, hint, f).typed(F::Mono, 12.5).ends().pad2(0.0, 6.0).rad(7.0); n.s.bg = NONE; n.s.line = NONE; n.h(30.0) }

// ---------- the window itself ----------
pub fn open_window() { unsafe { let h = win::hwnd(); if IsIconic(h).as_bool() { let _ = ShowWindow(h, SW_RESTORE); } else { let _ = ShowWindow(h, SW_SHOW); } let _ = SetForegroundWindow(h); } }
pub fn hide_window() { unsafe { let _ = ShowWindow(win::hwnd(), SW_HIDE); } crate::engine::icons::forget(); if !look(|a| std::mem::replace(&mut a.rt.spin, HashSet::new()).contains("")) { hint_once(); } later("rest", 12_000, || { if !win::shown() { unsafe { let _ = windows::Win32::System::ProcessStatus::K32EmptyWorkingSet(windows::Win32::System::Threading::GetCurrentProcess()); } } }); }
fn hint_once() { let f = sys::paths().data.join("tray-hint"); if f.exists() || sys::paths().alone { return; } let _ = std::fs::write(&f, sys::stamp()); let on = look(|a| a.rt.connected); tray::notify("V2Link is in the tray", if on { "Still connected. Click the V2Link icon near the clock to open it; right-click for quick actions." } else { "Click the V2Link icon near the clock to open it; right-click for quick actions." }, false); }
pub fn toggle_window() { unsafe { let h = win::hwnd(); if IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && GetForegroundWindow() == h { hide_window(); } else { open_window(); } } }
/// ends everything in the right order
pub fn quit() { go(|| { look(|a| a.save_now()); win::keep_place(); core::stop(); sysproxy::restore(); crate::engine::guard::stop(); crate::engine::datause::stop(); crate::engine::card::weak_stop(); crate::engine::games::boost_off(); crate::engine::friends::stop(); crate::engine::lan::stop(); crate::engine::road::stop(); tray::remove(); unsafe { let _ = PostMessageW(Some(win::hwnd()), WM_APP + 30, WPARAM(0), LPARAM(0)); } }); }
/// (worker)
pub fn kill_switch(on: bool) { pages::firewall::kill(on); }
/// what the window doesn’t deal with itself
pub fn message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if m == WM_APP + 30 { unsafe { let _ = DestroyWindow(h); } return Some(LRESULT(0)); } if tray::message(m, w, l) { return Some(LRESULT(0)); }
    match m { WM_SETTINGCHANGE => { later("theme", 300, || with(|a| if a.s().s("theme") == "system" { a.look_changed() })); None } WM_POWERBROADCAST if w.0 == 0x12 || w.0 == 7 => { go(|| event(Ev::Resume)); Some(LRESULT(1)) } WM_QUERYENDSESSION => Some(LRESULT(1)), WM_ENDSESSION if w.0 != 0 => { look(|a| a.save_now()); core::stop(); sysproxy::restore(); Some(LRESULT(0)) } _ => None }
}
pub fn debug(c: &str, r: &str) -> String {
    match c { "go" => { with(|a| a.go(r)); "ok".into() } "get" => look(|a| a.st.at(r).to_string()), "rt" => look(|a| format!("connected {} busy {} pid {} ip {} loc {} ping {:?} alert {:?} why {:?} down {:.0} up {:.0} auto {:?}", a.rt.connected, a.rt.busy, a.rt.pid, if a.rt.ip.is_empty() { "-" } else { "yes" }, a.rt.loc, a.rt.ping, a.rt.alert, a.rt.why, a.rt.down, a.rt.up, a.rt.auto_now)),
        "patch" => match serde_json::from_str(r) { Ok(v) => { with(|a| a.patch(v)); "ok".into() } Err(e) => e.to_string() }, "put" => { let (k, v) = r.split_once(' ').unwrap_or((r, "null")); match serde_json::from_str::<Value>(v) { Ok(v) => { with(|a| { a.st.put(k, v); a.save(); }); "ok".into() } Err(e) => e.to_string() } }
        "connect" => { flow::connect(); look(|a| format!("{} {}", a.rt.connected, a.rt.alert.replace('\n', " / "))) } "disconnect" => { flow::disconnect(false); "ok".into() } "test" => flow::test(true).to_string(), "hide" => { hide_window(); "ok".into() } "show" => { open_window(); "ok".into() } "quit" => { quit(); "ok".into() } "val" => look(|a| a.val(r).to_string()), "party" => pages::lan::debug(r), "admin" => crate::debug::admin(r), "pings" => { use crate::engine::nettools::{me, ping}; let (m, _) = me().unwrap(); let l: Vec<String> = std::thread::scope(|s| { let t: Vec<_> = [[1u8, 1, 1, 1], [8, 8, 8, 8], [9, 9, 9, 9]].iter().map(|x| s.spawn(move || format!("{:?}", ping(m, (*x).into(), 1800, 32, false, 128)))).collect(); t.into_iter().map(|t| t.join().unwrap()).collect() }); let st = format!("{:?}", crate::engine::links::stats().values().map(|s| (s.ms, s.loss, s.count)).collect::<Vec<_>>()); format!("{} | {st}", l.join(" ")) } _ => format!("unknown: {c}") }
}
#[allow(dead_code)] fn _d(_: dns::Ask) {}
