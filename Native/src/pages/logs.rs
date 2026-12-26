//! What the engine and V2Link wrote down.
use crate::app::{with, App};
use crate::engine::sys::{self, go};
use crate::engine::timer::later;
use crate::engine::core;
use crate::ui::{gfx::*, node::*, parts::*, theme::th};
use crate::{col, row, win};
pub fn view(a: &App, _u: &Ui) -> Node {
    let t = th(); let cur = a.tab("logs", "xray"); let bar = row![seg("logs/seg", &[("xray", "Engine"), ("app", "V2Link"), ("lan", "Own-host LAN"), ("config", "Current config")], &cur, false, |a, v| { a.tabs.insert("logs", v.into()); refresh(); }), grow(), check("logs/follow", "Keep updating", !a.rt.log_still, |a| { a.rt.log_still = !a.rt.log_still; refresh(); })].gap(10.0);
    let head = row![icon_btn("undo", "Back to settings", |a| a.go("settings:privacy")), text("Logs").disp().px(25.0).wt(600).share(1.0), icon_btn("copy", "Copy", |a| { let t = a.rt.log.clone(); a.copy(&t); }), icon_btn("folder", "Open the log folder", |_| { sys::open(&sys::s(&sys::paths().logs), "", ""); }), icon_btn("trash", "Clear", |a| { for f in [core::error_log(), sys::app_log(), core::access_log()] { sys::empty(&f); } a.toast("Logs cleared", 0); refresh(); })].gap(8.0).pad4(22.0, 26.0, 14.0, 26.0);
    let mut area = field("logs/text", if a.rt.log.is_empty() { "(empty)" } else { &a.rt.log }, "", |_, _| {}).area(200.0).locked().typed(F::Mono, 11.5); area.s.h = f32::NAN; area.s.grow = 1.0; area.s.bg = t.card; col![head, col![bar, area.rad(14.0)].gap(12.0).pad4(0.0, 26.0, 20.0, 26.0).grow()].key("page-logs").appear(210.0)
}
pub fn refresh() {
    go(|| {
        let cur = with(|a| (a.page == "logs").then(|| a.tab("logs", "xray"))); let Some(cur) = cur else { return };
        let t = match cur.as_str() { "xray" => sys::tail(&core::error_log(), 400), "app" => sys::tail(&sys::app_log(), 400), "lan" => sys::tail(&crate::engine::lan::log_file(), 400), _ => with(|a| match a.active() { None => "No server selected.".into(), Some(p) => crate::logic::config::build(&a.st, &a.running(&p), &a.options()).map_or_else(|e| e, |c| hide(&serde_json::to_string_pretty(&c).unwrap())) }) };
        let new = with(|a| { let n = a.rt.log != t; if n { a.rt.log = t; } n }); if new { let c = cur == "config"; win::post(move |u| if let Some(s) = u.sc.get_mut(&hash("logs/text")) { if c { s.to = 0.0; s.y = 0.0; } else if s.to >= s.full - s.view - 40.0 { s.to = 1e9; s.y = 1e9; } }); }
        if cur != "config" { later("logs", 2000, || if with(|a| a.page == "logs" && !a.rt.log_still) && win::shown() { refresh(); }); }
    });
}
/// without what a server is entered with
fn hide(t: &str) -> String { t.lines().map(|l| { let k = l.trim_start(); if ["\"id\":", "\"password\":", "\"pass\":", "\"publicKey\":", "\"secretKey\":", "\"auth\":", "\"preSharedKey\":"].iter().any(|x| k.starts_with(x)) { let i = l.find(':').unwrap(); format!("{}: \"••••••\"{}", &l[..i], if l.ends_with(',') { "," } else { "" }) } else { l.to_string() } }).collect::<Vec<_>>().join("\n") }

