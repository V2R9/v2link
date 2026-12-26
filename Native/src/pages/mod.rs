//! The pages of the window. Each builds what it shows from the program's state, whenever something changed.
use crate::app::App;
use crate::engine::sys::{self, local};
use crate::ui::{node::*, parts::*};
use crate::kids;
pub mod boost;
pub mod dns;
pub mod firewall;
pub mod games;
pub mod home;
pub mod lan;
pub mod logs;
pub mod network;
pub mod palette;
pub mod perf;
pub mod pick;
pub mod rules;
pub mod servers;
pub mod settings;
pub mod tools;

pub fn view(a: &App, u: &Ui) -> Node { match a.page.as_str() { "home" => home::view(a, u), "servers" => servers::view(a, u), "settings" => settings::view(a, u), "logs" => logs::view(a, u), "rules" => rules::view(a, u), "dns" => dns::view(a, u), "network" => network::view(a, u), "firewall" => firewall::view(a, u), "tools" => tools::view(a, u), "boost" => boost::view(a, u), "games" => games::view(a, u), "perf" => perf::view(a, u), "lan" => lan::view(a, u), p => page(p, "Coming", "This page is not in this version yet", vec![], kids![empty("info", "Not yet", "", kids![])], true) } }
/// a page was opened (or opened again); tab: "" = the one it had
pub fn enter(a: &mut App, tab: &str) {
    if !tab.is_empty() { if let Some(p) = ["settings", "firewall", "tools", "network", "logs"].into_iter().find(|p| *p == a.page) { a.tabs.insert(p, tab.into()); } }
    match a.page.as_str() { "logs" => logs::refresh(), "settings" => a.set_val("settings/q", ""), "network" => network::enter(a), "dns" => dns::enter(a), "firewall" => firewall::enter(a), "tools" => tools::enter(a), "boost" => boost::enter(a), "games" => games::enter(a), "perf" => perf::enter(a), "lan" => lan::enter(a), "home" => sys::go(|| network::beat(true)), _ => {} }
}
pub fn leave(a: &mut App) { match a.page.as_str() { "tools" => tools::leave(a), "lan" => lan::leave(a), _ => {} } }

pub fn day(ms: i64) -> String { if ms == 0 { return String::new(); } let t = local(ms); format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay) }
pub fn clock(ms: i64) -> String { let t = local(ms); format!("{:02}:{:02}", t.wHour, t.wMinute) }
pub fn date_time(ms: i64) -> String { if ms == 0 { "never".into() } else { format!("{} {}", day(ms), clock(ms)) } }
