//! Tables whose rows keep still while their numbers change.
use super::node::*;
use super::theme::th;
use crate::app::App;
use crate::engine::icons;
use crate::logic::common::now;
use crate::{kids, over, row};
use std::cmp::Ordering;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::Arc;

/// w > 0: points, w < 0: a share of what is left. al: 0 left, 1 middle, 2 right. low: left out when there is little room
#[derive(Clone, Copy)] pub struct Col { pub k: &'static str, pub t: &'static str, pub w: f32, pub al: u8, pub text: bool, pub sort: bool, pub low: bool }
pub const fn c(k: &'static str, t: &'static str, w: f32) -> Col { Col { k, t, w, al: 0, text: false, sort: true, low: false } }
impl Col { pub const fn right(mut self) -> Col { self.al = 2; self } pub const fn mid(mut self) -> Col { self.al = 1; self } pub const fn text(mut self) -> Col { self.text = true; self } pub const fn low(mut self) -> Col { self.low = true; self } pub const fn plain(mut self) -> Col { self.sort = false; self } }
pub type Sort = Option<(&'static str, bool)>;
/// the next click on a column: its natural direction, the other one, then the usual order again
pub fn next_sort(s: Sort, c: &Col) -> Sort { match s { Some((k, up)) if k == c.k => if up == c.text { Some((k, !c.text)) } else { None }, _ => Some((c.k, c.text)) } }
pub struct Line { pub key: String, pub cells: Vec<Node>, pub alpha: f32, pub menu: Option<H> }

static OVER: AtomicBool = AtomicBool::new(false);
pub static MOVED: AtomicI64 = AtomicI64::new(0);
/// a hand is working in the table: nothing may move under it
pub fn busy() -> bool { OVER.load(Relaxed) && now() - MOVED.load(Relaxed) < 6000 }

fn cell(c: &Col, n: Node) -> Node { let r = Node::new(K::Row, vec![n]).al(Al::Mid).ju(match c.al { 1 => Ju::Mid, 2 => Ju::End, _ => Ju::Start }); if c.w > 0.0 { r.w(c.w) } else { r.share(-c.w) } }
/// head, rows that can be seen, or a word when there are none. It fills the place it gets and scrolls inside
pub fn table(u: &Ui, key: &'static str, cols: &[Col], sort: Sort, n: usize, h: f32, empty: &str, line: impl Fn(usize) -> Line, on_sort: impl Fn(&mut App, &'static str) + Send + Sync + 'static) -> Node {
    let t = th(); let inside = format!("{key}/in"); OVER.store(u.over(&inside), Relaxed); let show: Vec<usize> = (0..cols.len()).filter(|i| !cols[*i].low || u.w > 1010.0).collect(); let f = Arc::new(on_sort);
    let head: Vec<Node> = show.iter().map(|i| { let c = &cols[*i]; let on = sort.filter(|s| s.0 == c.k); let f = f.clone(); let k = c.k; let mut x = row![text(c.t).px(11.5).wt(500).fix(), on.map(|s| pen(move |p, r, _| { let d = if s.1 { -1.6 } else { 1.6 }; p.path(vec![(r.x + 2.0, r.cy() - d), (r.cx(), r.cy() + d), (r.right() - 2.0, r.cy() - d)], th().label, 1.5, false, None, false); }).size(10.0))].gap(4.0).fix().fg(if on.is_some() { t.label } else { t.label2 }); if c.sort { x = x.hover_fg(t.label).key(&format!("{key}/th/{k}")).on(move |a| f(a, k)); } cell(c, x) }).collect();
    let (from, to) = u.span(key, n, h, 0.0); let mut rows = vec![]; if from > 0 { rows.push(space(1.0).h(from as f32 * h)); }
    for i in from..to { let l = line(i); let mut cells: Vec<Option<Node>> = l.cells.into_iter().map(Some).collect(); let v: Vec<Node> = show.iter().filter_map(|j| Some(cell(&cols[*j], cells.get_mut(*j)?.take()?))).collect(); let mut r = Node::new(K::Row, v).al(Al::Mid).gap(12.0).h(h).pad2(0.0, 16.0).hover(t.fill).key(&format!("{key}/{}", l.key)); if l.alpha < 1.0 { r = r.alpha(l.alpha); } r.act(); if let Some(m) = l.menu { r.act().menu = Some(m); } r.kids.push(Node::new(K::Col, vec![]).h(1.0).bg(t.sep).abs(14.0, f32::NAN, 14.0, 0.0)); rows.push(r); }
    if to < n { rows.push(space(1.0).h((n - to) as f32 * h)); }
    let mut b = Node::new(K::Col, if n == 0 { kids![over![text(empty).lines(0).mid().fg(t.label2).maxw(440.0)].al(Al::Mid).pad2(54.0, 20.0)] } else { kids![Node::new(K::Row, head).al(Al::Mid).gap(12.0).h(34.0).pad2(0.0, 16.0), Node::new(K::Col, vec![]).h(1.0).bg(t.sep), scroll(key, Node::new(K::Col, rows))] }).bg(t.card).line(t.line).rad(14.0).key(&inside); b.s.clip = true; b.act(); b
}
/// two lines: what it is, and something about it
pub fn two(a: &str, b: &str) -> Node { Node::new(K::Col, kids![text(a).px(12.5), text(b).px(11.0).fg(th().label2)]).gap(1.0).share(1.0) }
pub fn num(s: impl Into<String>) -> Node { text(s).px(12.5).right().fix() }
pub fn dash() -> Node { text("–").px(12.5).fg(th().label3).fix() }
/// the picture of a program, or its first letter
pub fn app_icon(path: &str, name: &str, size: f32) -> Node { let t = th(); match icons::get(path) { Some(p) => Node::new(K::Img(p), vec![]).size(size).rad(size * 0.22), None => over![text(name.chars().next().unwrap_or('?').to_uppercase().to_string()).disp().px(size * 0.46).wt(600).fix()].al(Al::Mid).size(size).rad(size * 0.27).bg(t.fill2).fg(t.label2) } }

/// where a row stands
pub trait Kept: Clone { fn key(&self) -> &str; fn gone(&mut self) -> &mut i64; }
#[derive(Default)] pub struct Calm { sig: String, at: i64 }
impl Calm {
    /// Rows come, go and change places together, not one by one, and never under a hand that is working there. sig: another view or
    /// another order asked for by hand counts at once
    pub fn settle<T: Kept>(&mut self, sig: String, old: Vec<T>, want: Vec<T>, every: i64, linger: i64, at_once: bool, cmp: impl Fn(&T, &T) -> Ordering) -> Vec<T> {
        let t = now(); if at_once || self.sig != sig { let mut w = want; w.sort_by(|a, b| cmp(a, b)); self.sig = sig; self.at = t; return w; }
        let mut m: std::collections::HashMap<String, T> = want.into_iter().map(|x| (x.key().to_string(), x)).collect(); let mut l: Vec<T> = old.into_iter().map(|mut o| match m.remove(o.key()) { Some(x) => x, None => { if *o.gone() == 0 { *o.gone() = t; } o } }).collect();
        if busy() || t - self.at < every - 60 { return l; } self.at = t; l.retain_mut(|x| { let g = *x.gone(); g == 0 || t - g < linger }); l.extend(m.into_values()); l.sort_by(|a, b| cmp(a, b)); l
    }
}
