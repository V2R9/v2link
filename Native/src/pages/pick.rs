//! Choosing a program: one that runs, one that used the internet, or any file.
use super::network;
use crate::app::{with, App};
use crate::engine::programs::{self, path_of};
use crate::engine::{files, netstat, sys::go};
use crate::logic::text::file_name;
use crate::ui::node::text;
use crate::ui::table::{app_icon, two};
use crate::ui::{node::*, parts::*, theme::th};
use crate::{col, kids, row, win};
use std::collections::BTreeMap;
use std::sync::Arc;
#[derive(Clone, Default)] pub struct Picked { pub name: String, pub title: String, pub path: String }
pub fn open(a: &mut App, title: &str, f: impl Fn(&mut App, Picked) + Send + Sync + 'static) {
    a.set_val("pick/q", ""); let f = Arc::new(f); let g = f.clone(); let done: H = Arc::new(move |_| { let g = g.clone(); go(move || { if let Some(p) = files::open("Programs|*.exe|All files|*.*") { let path = p.to_string_lossy().into_owned(); let k = Picked { name: file_name(&path).into(), title: programs::name(&path), path }; with(|a| { a.sheet = None; g(a, k) }); } }); });
    let _ = network::running(a); if a.net.conns.is_empty() { go(|| network::read(true)); }
    a.open_sheet("pick", title, Some(("Browse…", done)), move |a, u| {
        let q = a.val("pick/q").trim().to_lowercase(); let mut m: BTreeMap<String, Picked> = BTreeMap::new(); let mut put = |key: &str, title: &str| if key.contains('\\') && !key.contains('|') && !programs::is_own(key) { m.entry(format!("{}\n{}", title.to_lowercase(), key.to_lowercase())).or_insert_with(|| Picked { name: file_name(key).into(), title: title.into(), path: key.into() }); };
        for (c, ..) in &a.net.conns { if !c.own { put(&c.path, &programs::name(&c.path)); } } for r in &a.net.running { put(&r.key, &r.name); } for k in a.net.live.keys() { put(k, &programs::name(path_of(k))); }
        let l: Vec<Picked> = m.into_values().filter(|x| q.is_empty() || x.title.to_lowercase().contains(&q) || x.path.to_lowercase().contains(&q)).collect(); let n = l.len(); const H: f32 = 48.0; let (from, to) = u.span("sheet/pick", n, H, 60.0); let t = th(); let mut rows = vec![]; if from > 0 { rows.push(space(1.0).h(from as f32 * H)); }
        for x in &l[from..to] { let (f, y) = (f.clone(), x.clone()); rows.push(click(row![app_icon(&x.path, &x.title, 28.0), two(&x.title, &x.path)].gap(11.0).h(H).pad2(0.0, 14.0), move |a| { a.sheet = None; f(a, y.clone()) }).key(&format!("pick/{}", x.path.to_lowercase()))); } if to < n { rows.push(space(1.0).h((n - to) as f32 * H)); } if n == 0 { rows.push(text("No apps found. Use Browse… to pick a program.").mid().lines(0).fg(t.label2).pad2(26.0, 16.0)); }
        kids![col![search("pick/q", a.val("pick/q"), "Search running apps", |a, s| a.set_val("pick/q", s)), card(rows).minh(300.0)].gap(12.0)]
    }); win::focus("pick/q"); let _ = netstat::busy;
}
