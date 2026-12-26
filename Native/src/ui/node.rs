//! What the window shows is a tree that the pages build anew whenever something changed. Here the tree gets its places, is turned
//! into a list of things to draw, and says what lies under the mouse.
use super::gfx::*;
use super::theme::th;
use crate::app::App;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub type H = Arc<dyn Fn(&mut App) + Send + Sync>;
pub type HS = Arc<dyn Fn(&mut App, &str) + Send + Sync>;
pub type HF = Arc<dyn Fn(&mut App, f32) + Send + Sync>;
pub type Pen = Rc<dyn Fn(&mut Paint, R, Flags)>;
pub const WIDE: f32 = 100_000.0;
const NAN: f32 = f32::NAN;

#[derive(Clone, Copy, PartialEq)] pub enum Al { Start, Mid, End, Fill }
#[derive(Clone, Copy, PartialEq)] pub enum Ju { Start, Mid, End, Between }
#[derive(Clone, Copy, Default)] pub struct Flags { pub hover: bool, pub down: bool, pub focus: bool, pub off: bool, pub mx: f32, pub my: f32, pub id: u64 }
pub struct InputSpec { pub value: String, pub hint: String, pub multi: bool, pub secret: bool, pub locked: bool,
    /// on: with every letter. done: once, when the typing is over
    pub on: Option<HS>, pub done: Option<HS>, pub enter: Option<H>, pub font: F, pub size: f32, pub right: bool }
pub enum K { Row, Col, Over, Wrap, Grid { min: f32, max: usize }, Text(Box<Spec>), Icon(&'static str, bool), Img(Arc<Pixels>), Pen(Pen), Input(Box<InputSpec>), Scroll, Held(Rc<Node>) }

#[derive(Clone)]
pub struct Style {
    pub w: f32, pub h: f32, pub minw: f32, pub maxw: f32, pub minh: f32, pub maxh: f32, pub grow: f32, pub shrink: f32, pub pad: [f32; 4], pub mar: [f32; 4], pub gap: f32, pub al: Al, pub ju: Ju, pub own: Option<Al>, pub ratio: f32,
    pub bg: C, pub shade: bool, pub line: C, pub lw: f32, pub rad: f32, pub fg: C, pub hbg: C, pub hfg: C, pub hline: C, pub alpha: f32, pub clip: bool, pub abs: Option<[f32; 4]>, pub inset: f32, pub ring: C, pub rise: f32, pub zero: bool, pub shadow: bool,
}
impl Default for Style {
    fn default() -> Style { Style { w: NAN, h: NAN, minw: 0.0, maxw: WIDE, minh: 0.0, maxh: WIDE, grow: 0.0, shrink: 1.0, pad: [0.0; 4], mar: [0.0; 4], gap: 0.0, al: Al::Fill, ju: Ju::Start, own: None, ratio: 0.0, bg: NONE, shade: false, line: NONE, lw: 1.0, rad: 0.0, fg: NONE, hbg: NONE, hfg: NONE, hline: NONE, alpha: 1.0, clip: false, abs: None, inset: 0.0, ring: NONE, rise: 1.0, zero: false, shadow: false } }
}
#[derive(Default, Clone)]
pub struct Act { pub click: Option<H>, pub twice: Option<H>, pub menu: Option<H>, pub slide: Option<HF>, pub tip: Option<Arc<str>>, pub off: bool, pub hand: bool, pub text: bool, pub wall: bool, pub track: bool, pub bar: Option<u64>, pub keys: Option<Arc<dyn Fn(&mut App, i32) + Send + Sync>> }
/// In a box: building a page hands every node on many times
pub struct Node(Box<Body>);
impl std::ops::Deref for Node { type Target = Body; fn deref(&self) -> &Body { &self.0 } }
impl std::ops::DerefMut for Node { fn deref_mut(&mut self) -> &mut Body { &mut self.0 } }
pub struct Body { pub k: K, pub kids: Vec<Node>, pub s: Style, pub mark: u8, pub key: u64, pub act: Option<Box<Act>>, id: Cell<u64>, r: Cell<R>, m: Cell<[(f32, f32, f32); 2]> }

pub trait Kids { fn add(self, v: &mut Vec<Node>); }
impl Kids for Node { fn add(self, v: &mut Vec<Node>) { v.push(self) } }
impl Kids for Option<Node> { fn add(self, v: &mut Vec<Node>) { v.extend(self) } }
impl Kids for Vec<Node> { fn add(self, v: &mut Vec<Node>) { v.extend(self) } }
#[macro_export] macro_rules! kids { ($($x:expr),* $(,)?) => {{ #[allow(unused_mut)] let mut v: Vec<$crate::ui::node::Node> = Vec::new(); $($crate::ui::node::Kids::add($x, &mut v);)* v }}; }
#[macro_export] macro_rules! row { ($($x:expr),* $(,)?) => { $crate::ui::node::Node::new($crate::ui::node::K::Row, $crate::kids![$($x),*]).al($crate::ui::node::Al::Mid) }; }
#[macro_export] macro_rules! col { ($($x:expr),* $(,)?) => { $crate::ui::node::Node::new($crate::ui::node::K::Col, $crate::kids![$($x),*]) }; }
#[macro_export] macro_rules! over { ($($x:expr),* $(,)?) => { $crate::ui::node::Node::new($crate::ui::node::K::Over, $crate::kids![$($x),*]) }; }
#[macro_export] macro_rules! wrap { ($($x:expr),* $(,)?) => { $crate::ui::node::Node::new($crate::ui::node::K::Wrap, $crate::kids![$($x),*]) }; }

pub fn pen(f: impl Fn(&mut Paint, R, Flags) + 'static) -> Node { Node::new(K::Pen(Rc::new(f)), vec![]) }
pub fn text(s: impl Into<String>) -> Node { words(s.into()) }
fn words(s: String) -> Node { Node::new(K::Text(Box::new(Spec::new(s))), vec![]) }
pub fn icon(n: &'static str) -> Node { Node::new(K::Icon(n, false), vec![]).size(16.0) }
pub fn grow() -> Node { Node::new(K::Col, vec![]).grow() }
pub fn space(h: f32) -> Node { Node::new(K::Col, vec![]).h(h).w(h).fix() }
pub fn scroll(key: &str, kid: Node) -> Node { Node::new(K::Scroll, vec![kid]).key(key).grow() }
pub fn grid(min: f32, max: usize, kids: Vec<Node>) -> Node { Node::new(K::Grid { min, max }, kids) }

#[allow(dead_code)]
impl Node {
    pub fn new(k: K, kids: Vec<Node>) -> Node { Node(Box::new(Body { k, kids, s: Style::default(), mark: 0, key: 0, act: None, id: Cell::new(0), r: Cell::new(R::default()), m: Cell::new([(NAN, 0.0, 0.0); 2]) })) }
    pub fn key(mut self, k: &str) -> Node { self.key = hash(k); self }
    pub fn w(mut self, v: f32) -> Node { self.s.w = v; self.s.shrink = 0.0; self }
    pub fn h(mut self, v: f32) -> Node { self.s.h = v; self }
    pub fn size(self, v: f32) -> Node { self.w(v).h(v) }
    pub fn minw(mut self, v: f32) -> Node { self.s.minw = v; self }
    pub fn maxw(mut self, v: f32) -> Node { self.s.maxw = v; self }
    pub fn minh(mut self, v: f32) -> Node { self.s.minh = v; self }
    pub fn maxh(mut self, v: f32) -> Node { self.s.maxh = v; self }
    pub fn grow(mut self) -> Node { self.s.grow = 1.0; self }
    /// takes a share of the place, whatever it holds
    pub fn share(mut self, v: f32) -> Node { self.s.grow = v; self.s.zero = true; self }
    pub fn fix(mut self) -> Node { self.s.shrink = 0.0; self }
    pub fn pad(mut self, v: f32) -> Node { self.s.pad = [v; 4]; self }
    /// top/bottom, left/right
    pub fn pad2(mut self, y: f32, x: f32) -> Node { self.s.pad = [y, x, y, x]; self }
    /// top, right, bottom, left
    pub fn pad4(mut self, t: f32, r: f32, b: f32, l: f32) -> Node { self.s.pad = [t, r, b, l]; self }
    pub fn mar(mut self, t: f32, r: f32, b: f32, l: f32) -> Node { self.s.mar = [t, r, b, l]; self }
    pub fn top(mut self, v: f32) -> Node { self.s.mar[0] = v; self }
    pub fn gap(mut self, v: f32) -> Node { self.s.gap = v; self }
    pub fn al(mut self, a: Al) -> Node { self.s.al = a; self }
    pub fn ju(mut self, j: Ju) -> Node { self.s.ju = j; self }
    pub fn own(mut self, a: Al) -> Node { self.s.own = Some(a); self }
    pub fn ratio(mut self, v: f32) -> Node { self.s.ratio = v; self }
    pub fn bg(mut self, c: C) -> Node { self.s.bg = c; self }
    pub fn line(mut self, c: C) -> Node { self.s.line = c; self }
    pub fn lw(mut self, w: f32) -> Node { self.s.lw = w; self }
    pub fn rad(mut self, v: f32) -> Node { self.s.rad = v; self }
    pub fn fg(mut self, c: C) -> Node { self.s.fg = c; self }
    pub fn hover(mut self, bg: C) -> Node { self.s.hbg = bg; self }
    pub fn hover_fg(mut self, c: C) -> Node { self.s.hfg = c; self }
    pub fn hover_line(mut self, c: C) -> Node { self.s.hline = c; self }
    pub fn alpha(mut self, v: f32) -> Node { self.s.alpha *= v; self }
    pub fn clip(mut self) -> Node { self.s.clip = true; self }
    /// left, top, right, bottom inside the parent; NAN: not said
    pub fn abs(mut self, l: f32, t: f32, r: f32, b: f32) -> Node { self.s.abs = Some([l, t, r, b]); self }
    /// comes up softly when it is there for the first time (it needs a key)
    pub fn appear(mut self, ms: f32) -> Node { self.s.rise = -ms; self }
    pub fn shadow(mut self) -> Node { self.s.shadow = true; self }
    fn spec(mut self, f: impl FnOnce(&mut Spec)) -> Node { if let K::Text(t) = &mut self.k { f(t); } self }
    pub fn px(self, v: f32) -> Node { self.spec(|t| t.size = v) }
    pub fn wt(self, v: u16) -> Node { self.spec(|t| t.weight = v) }
    pub fn lh(self, v: f32) -> Node { self.spec(|t| t.lh = v) }
    pub fn disp(self) -> Node { self.spec(|t| t.font = F::Disp) }
    pub fn mono(self) -> Node { self.spec(|t| t.font = F::Mono) }
    pub fn lines(self, n: u16) -> Node { self.spec(|t| t.lines = n) }
    pub fn mid(self) -> Node { self.spec(|t| t.align = 1) }
    pub fn right(self) -> Node { self.spec(|t| t.align = 2) }
    pub fn under(self) -> Node { self.spec(|t| t.line = 1) }
    pub fn strike(self) -> Node { self.spec(|t| t.line = 2) }
    /// words between two * are bold and bright
    pub fn rich(self) -> Node { let c = th().label; self.spec(|t| t.rich = Some((c, 600))) }
    pub fn act(&mut self) -> &mut Act { self.act.get_or_insert_with(Default::default) }
    pub fn on(self, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { self.on_h(Arc::new(f)) }
    pub fn on_h(mut self, f: H) -> Node { self.act().click = Some(f); self }
    pub fn twice(self, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { self.twice_h(Arc::new(f)) }
    fn twice_h(mut self, f: H) -> Node { self.act().twice = Some(f); self }
    pub fn menu(self, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { self.menu_h(Arc::new(f)) }
    fn menu_h(mut self, f: H) -> Node { self.act().menu = Some(f); self }
    pub fn slide(mut self, f: impl Fn(&mut App, f32) + Send + Sync + 'static) -> Node { self.act().slide = Some(Arc::new(f)); self }
    pub fn tip(mut self, s: impl Into<Arc<str>>) -> Node { let s: Arc<str> = s.into(); if !s.is_empty() { self.act().tip = Some(s); } self }
    pub fn off(mut self, v: bool) -> Node { if v { self.act().off = true; self.s.alpha *= 0.42; } self }
    pub fn hand(mut self) -> Node { self.act().hand = true; self }
    pub fn track(mut self) -> Node { self.act().track = true; self }
    pub fn wall(mut self) -> Node { self.act().wall = true; self }

    // ---------- sizes ----------
    fn flow(&self) -> impl Iterator<Item = &Node> { self.kids.iter().filter(|k| k.s.abs.is_none()) }
    pub fn measure(&self, g: &mut Gfx, avail: f32) -> (f32, f32) {
        for m in self.m.get() { if m.0 == avail { return (m.1, m.2); } }
        let s = &self.s; let (px, py) = (s.pad[1] + s.pad[3], s.pad[0] + s.pad[2]); let out = if s.w.is_nan() { avail.min(s.maxw).max(s.minw) } else { s.w }; let inner = if out >= WIDE { WIDE } else { (out - px).max(0.0) };
        let (mut w, mut h) = match &self.k {
            K::Text(t) => { let (_, w, h) = g.text(t, inner); (w, h) } K::Icon(..) | K::Img(_) | K::Pen(_) => (0.0, 0.0), K::Held(n) => n.measure(g, inner), K::Input(i) => (120.0, if i.multi { 80.0 } else { 0.0 }),
            K::Row => { let ws = self.widths(g, inner); let mut h = 0.0f32; for (k, w) in self.flow().zip(&ws) { h = h.max(k.measure(g, *w).1 + k.s.mar[0] + k.s.mar[2]); } (ws.iter().sum::<f32>() + self.flow().map(|k| k.s.mar[1] + k.s.mar[3]).sum::<f32>() + self.gaps(), h) }
            K::Col | K::Over => { let over = matches!(self.k, K::Over); let (mut w, mut h) = (0.0f32, 0.0f32); for k in self.flow() { let kw = self.across(k, g, inner); let kh = k.measure(g, kw).1 + k.s.mar[0] + k.s.mar[2]; let nat = if inner >= WIDE { kw } else { k.measure(g, WIDE).0.min(kw) }; w = w.max(nat + k.s.mar[1] + k.s.mar[3]); if over { h = h.max(kh); } else { h += kh; } } (w, if over { h } else { h + self.gaps() }) }
            K::Scroll => { let k = &self.kids[0]; let (w, h) = k.measure(g, inner); (w, h) }
            K::Wrap => { let mut w = 0.0f32; let mut h = 0.0; for l in self.lines_of(g, inner) { w = w.max(l.1); h += l.2 + if h > 0.0 { s.gap } else { 0.0 }; } (w, h) }
            K::Grid { .. } => { let (n, cw) = self.cells(inner); let all: Vec<&Node> = self.flow().collect(); let mut h = 0.0; for c in all.chunks(n) { let mut rh = 0.0f32; for k in c { rh = rh.max(k.measure(g, cw).1); } h += rh + if h > 0.0 { s.gap } else { 0.0 }; } (if inner >= WIDE { cw * all.len() as f32 } else { inner }, h) }
        };
        w = if s.w.is_nan() { (w + px).max(s.minw).min(s.maxw) } else { s.w }; h = if !s.h.is_nan() { s.h } else if s.ratio > 0.0 { (if avail < WIDE { out } else { w }) / s.ratio } else { h + py }.max(s.minh).min(s.maxh);
        let m = self.m.get(); self.m.set([(avail, w, h), m[0]]); (w, h)
    }
    fn gaps(&self) -> f32 { self.s.gap * (self.flow().count().max(1) - 1) as f32 }
    /// the width of a child of a column
    fn across(&self, k: &Node, g: &mut Gfx, inner: f32) -> f32 {
        let room = if inner >= WIDE { WIDE } else { (inner - k.s.mar[1] - k.s.mar[3]).max(0.0) }; if !k.s.w.is_nan() { return k.s.w.min(room); } if room >= WIDE || k.s.own.unwrap_or(self.s.al) != Al::Fill { return k.measure(g, WIDE).0.min(room); } room.min(k.s.maxw).max(k.s.minw)
    }
    /// the widths of the children of a row
    fn widths(&self, g: &mut Gfx, inner: f32) -> Vec<f32> {
        let ks: Vec<&Node> = self.flow().collect(); let mut ws: Vec<f32> = ks.iter().map(|k| if !k.s.w.is_nan() { k.s.w } else if k.s.zero && inner < WIDE { 0.0 } else { k.measure(g, WIDE).0 }).collect(); if inner >= WIDE { return ws; }
        let room = inner - ks.iter().map(|k| k.s.mar[1] + k.s.mar[3]).sum::<f32>() - self.gaps(); let start = ws.clone(); let mut set = vec![false; ks.len()]; // set: at its smallest or greatest width
        for _ in 0..5 {
            let used: f32 = ws.iter().sum(); let left = room - used; let free = |i: usize| !set[i];
            if left > 0.5 { let all: f32 = (0..ks.len()).filter(|i| free(*i)).map(|i| ks[i].s.grow).sum(); if all <= 0.0 { break; } for i in 0..ks.len() { if !set[i] { ws[i] += left * ks[i].s.grow / all; } } }
            else if left < -0.5 { let all: f32 = (0..ks.len()).filter(|i| free(*i)).map(|i| ks[i].s.shrink * ws[i]).sum(); if all <= 0.0 { break; } for i in 0..ks.len() { if !set[i] { ws[i] += left * ks[i].s.shrink * ws[i] / all; } } }
            let mut again = false; for (i, k) in ks.iter().enumerate() { if set[i] || !k.s.w.is_nan() { continue; } if ws[i] < k.s.minw - 0.01 { ws[i] = k.s.minw; set[i] = true; again = true; } else if ws[i] > k.s.maxw + 0.01 { ws[i] = k.s.maxw; set[i] = true; again = true; } }
            if !again { break; } for i in 0..ks.len() { if !set[i] { ws[i] = start[i]; } } // the others share what is left now
        }
        ws
    }
    fn lines_of(&self, g: &mut Gfx, inner: f32) -> Vec<(Vec<(usize, f32, f32)>, f32, f32)> {
        let mut out: Vec<(Vec<(usize, f32, f32)>, f32, f32)> = vec![];
        for (i, k) in self.kids.iter().enumerate().filter(|(_, k)| k.s.abs.is_none()) { let w = if k.s.w.is_nan() { k.measure(g, WIDE).0.min(inner) } else { k.s.w }; let h = k.measure(g, w).1; match out.last_mut() { Some(l) if l.1 + self.s.gap + w <= inner + 0.5 => { l.1 += self.s.gap + w; l.2 = l.2.max(h); l.0.push((i, w, h)); } _ => out.push((vec![(i, w, h)], w, h)) } } out
    }
    fn cells(&self, inner: f32) -> (usize, f32) { let K::Grid { min, max } = self.k else { unreachable!() }; if inner >= WIDE { return (self.kids.len().max(1), min); } let n = (((inner + self.s.gap) / (min + self.s.gap)).floor() as usize).clamp(1, max.max(1)); (n, (inner - self.s.gap * (n - 1) as f32) / n as f32) }

    // ---------- places ----------
    pub fn place(&self, g: &mut Gfx, u: &mut Ui, r: R, id: u64) {
        let snap = |v: f32, s: f32| (v * s).round() / s; let k = g.scale; let r = { let (x, y) = (snap(r.x, k), snap(r.y, k)); R::new(x, y, snap(r.right(), k) - x, snap(r.bottom(), k) - y) }; self.r.set(r); let id = if self.key != 0 { self.key } else { id }; self.id.set(id);
        let s = &self.s; let c = R::new(r.x + s.pad[3], r.y + s.pad[0], (r.w - s.pad[1] - s.pad[3]).max(0.0), (r.h - s.pad[0] - s.pad[2]).max(0.0)); let sub = |i: usize| id.wrapping_mul(0x100_0000_01b3) ^ (i as u64 + 1);
        for (i, k) in self.kids.iter().enumerate() {
            let Some([l, t, rr, b]) = k.s.abs else { continue }; let room = (r.w - if l.is_nan() { 0.0 } else { l } - if rr.is_nan() { 0.0 } else { rr }).max(0.0); let w = if !k.s.w.is_nan() { k.s.w } else if !l.is_nan() && !rr.is_nan() { room } else { k.measure(g, WIDE).0.min(room) };
            let h = if !k.s.h.is_nan() { k.s.h } else if !t.is_nan() && !b.is_nan() { r.h - t - b } else { k.measure(g, w).1 }; k.place(g, u, R::new(if !l.is_nan() { r.x + l } else { r.right() - rr - w }, if !t.is_nan() { r.y + t } else { r.bottom() - b - h }, w, h), sub(i));
        }
        if let K::Held(n) = &self.k { n.place(g, u, c, sub(0)); }
        let flow: Vec<(usize, &Node)> = self.kids.iter().enumerate().filter(|(_, k)| k.s.abs.is_none()).collect(); if flow.is_empty() { return; }
        match &self.k {
            K::Row => {
                let ws = self.widths(g, c.w); let used = ws.iter().sum::<f32>() + flow.iter().map(|(_, k)| k.s.mar[1] + k.s.mar[3]).sum::<f32>() + self.gaps(); let free = (c.w - used).max(0.0); let (mut x, step) = match s.ju { Ju::Start => (c.x, 0.0), Ju::Mid => (c.x + free / 2.0, 0.0), Ju::End => (c.x + free, 0.0), Ju::Between => (c.x, if flow.len() > 1 { free / (flow.len() - 1) as f32 } else { 0.0 }) };
                for ((i, k), w) in flow.iter().zip(&ws) {
                    let m = k.s.mar; let room = c.h - m[0] - m[2]; let al = k.s.own.unwrap_or(s.al); let h = if al == Al::Fill && k.s.h.is_nan() { room.min(k.s.maxh) } else { k.measure(g, *w).1 }; let y = match al { Al::Mid => c.y + m[0] + (room - h) / 2.0, Al::End => c.y + m[0] + room - h, _ => c.y + m[0] };
                    x += m[3]; k.place(g, u, R::new(x, y, *w, h), sub(*i)); x += w + m[1] + s.gap + step;
                }
            }
            K::Col => {
                let ws: Vec<f32> = flow.iter().map(|(_, k)| self.across(k, g, c.w)).collect(); let mut hs: Vec<f32> = flow.iter().zip(&ws).map(|((_, k), w)| if matches!(k.k, K::Scroll) && k.s.grow > 0.0 { k.s.minh } else { k.measure(g, *w).1 }).collect(); let used = hs.iter().sum::<f32>() + flow.iter().map(|(_, k)| k.s.mar[0] + k.s.mar[2]).sum::<f32>() + self.gaps(); let mut free = c.h - used;
                let all: f32 = flow.iter().map(|(_, k)| k.s.grow).sum(); if free > 0.0 && all > 0.0 { for ((_, k), h) in flow.iter().zip(hs.iter_mut()) { *h = (*h + free * k.s.grow / all).min(k.s.maxh); } free = 0.0; } else if free < 0.0 { for ((_, k), h) in flow.iter().zip(hs.iter_mut()) { if matches!(k.k, K::Scroll) { let n = (*h + free).max(k.s.minh); free += *h - n; *h = n; } } }
                let free = free.max(0.0); let (mut y, step) = match s.ju { Ju::Start => (c.y, 0.0), Ju::Mid => (c.y + free / 2.0, 0.0), Ju::End => (c.y + free, 0.0), Ju::Between => (c.y, if flow.len() > 1 { free / (flow.len() - 1) as f32 } else { 0.0 }) };
                for (((i, k), w), h) in flow.iter().zip(&ws).zip(&hs) { let m = k.s.mar; let room = c.w - m[1] - m[3]; let x = c.x + m[3] + match k.s.own.unwrap_or(s.al) { Al::Mid => (room - w) / 2.0, Al::End => room - w, _ => if *w < room && k.s.maxw < WIDE && k.s.own.is_none() && s.ju == Ju::Start && s.al == Al::Fill && k.s.w.is_nan() && self.centred() { (room - w) / 2.0 } else { 0.0 } }; y += m[0]; k.place(g, u, R::new(x, y, *w, *h), sub(*i)); y += h + m[2] + s.gap + step; }
            }
            K::Over => for (i, k) in flow { let w = self.across(k, g, c.w); let h = if k.s.h.is_nan() && k.s.own.unwrap_or(s.al) == Al::Fill { c.h - k.s.mar[0] - k.s.mar[2] } else { k.measure(g, w).1 }; let (dx, dy) = match k.s.own.unwrap_or(s.al) { Al::Mid => ((c.w - w) / 2.0, (c.h - h) / 2.0), Al::End => (c.w - w, c.h - h), _ => (k.s.mar[3], k.s.mar[0]) }; k.place(g, u, R::new(c.x + dx, c.y + dy, w, h), sub(i)); },
            K::Wrap => { let ls = self.lines_of(g, c.w); let mut y = c.y; for (l, lw, lh) in ls { let mut x = match s.ju { Ju::Mid => c.x + (c.w - lw) / 2.0, Ju::End => c.right() - lw, _ => c.x }; for (i, w, h) in l { self.kids[i].place(g, u, R::new(x, y + (lh - h) / 2.0, w, h), sub(i)); x += w + s.gap; } y += lh + s.gap; } }
            K::Grid { .. } => { let (n, cw) = self.cells(c.w); let mut y = c.y; for ch in flow.chunks(n) { let mut rh = 0.0f32; for (_, k) in ch { rh = rh.max(k.measure(g, cw).1); } for (j, (i, k)) in ch.iter().enumerate() { k.place(g, u, R::new(c.x + j as f32 * (cw + s.gap), y, cw, rh), sub(*i)); } y += rh + s.gap; } }
            K::Scroll => { let k = &self.kids[0]; let h = k.measure(g, c.w).1.max(c.h); let sc = u.sc.entry(id).or_default(); let end = self.mark == 7 && (sc.full == 0.0 || sc.to >= sc.full - sc.view - 4.0); sc.view = c.h; sc.full = h; sc.used = true; let max = (h - c.h).max(0.0); if end { sc.to = max; sc.y = max; } sc.to = sc.to.clamp(0.0, max); sc.y = sc.y.clamp(0.0, max); let y = sc.y; k.place(g, u, R::new(c.x, c.y - y, c.w, h), sub(0)); }
            _ => {}
        }
    }
    fn centred(&self) -> bool { self.s.ring == CENTRED }

    // ---------- the list of things to draw ----------
    pub fn paint(&self, p: &mut Paint, fg: C) {
        let s = &self.s; let mut r = self.r.get(); let rise = if s.rise < 0.0 { p.enter(self.id.get(), -s.rise) } else { 1.0 }; if rise < 1.0 { self.shift((1.0 - rise) * 9.0); r = self.r.get(); } if !r.meets(&p.clip) && self.kids.iter().all(|k| k.s.abs.is_none()) { return; }
        let id = self.id.get(); let keep = p.alpha; p.alpha *= s.alpha * rise; let mut f = Flags { id, ..Default::default() }; let mut fg = if s.fg == NONE { fg } else { s.fg };
        if let Some(a) = &self.act {
            f.off = a.off; let v = r.and(&p.clip); p.u.hits.push(Hit { r: v, full: r, id, act: Rc::new((**a).clone()) }); if !a.off && !v.empty() { f.hover = p.u.hovers.contains(&id); f.down = p.u.down == id && f.hover; f.focus = p.u.focus == id && p.u.ring; f.mx = p.u.mx - r.x; f.my = p.u.my - r.y; if a.click.is_some() || a.keys.is_some() { p.u.stops.push(id); } }
        }
        let t = if s.hbg != NONE || s.hfg != NONE || s.hline != NONE { p.tween(id, 0, if f.hover { 1.0 } else { 0.0 }, 130.0) } else { 0.0 };
        if s.hfg != NONE { fg = fg.mix(s.hfg, t); } let b = r.inset(s.inset); if s.shadow { crate::win::shadow(p, b, s.rad, 1.0); }
        let bg = if s.hbg != NONE { if s.bg == NONE { s.hbg.a(t) } else { s.bg.mix(s.hbg, t) } } else { s.bg }; if bg != NONE && bg.alpha() > 0.0 { p.fill(b, s.rad, bg); if s.shade && th().shade.alpha() > 0.0 { p.ink(b, s.rad, Ink::Down(th().shade.a(p.alpha), th().shade.a(0.0), b.y, b.y + 110.0)); } }
        if f.focus { p.line(R::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0), s.rad + 3.0, 2.0, th().accent.a(0.7)); }
        let clip = p.clip; if s.clip || matches!(self.k, K::Scroll) { p.clip = clip.and(&r); }
        match &self.k {
            K::Text(t) => { let c = R::new(r.x + s.pad[3], r.y + s.pad[0], r.w - s.pad[1] - s.pad[3], r.h); p.text(t, c, fg); }
            K::Icon(n, solid) => { let c = fg.a(p.alpha); p.push(R::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), Cmd::Icon { n, r, c, w: 1.7, solid: *solid }); }
            K::Img(i) => { let al = p.alpha; p.push(r, Cmd::Img { p: i.clone(), r, rad: s.rad, alpha: al }); } K::Pen(d) => { let d = d.clone(); d(p, r, f); } K::Input(i) => super::edit::paint(p, self, i, r, id, f), K::Held(n) => n.paint(p, fg),
            _ => for k in &self.kids { k.paint(p, fg); },
        }
        if matches!(self.k, K::Scroll) { self.bar(p, r, id); } p.clip = clip;
        let lc = if s.hline != NONE { s.line.mix(s.hline, t) } else { s.line }; if lc != NONE { p.line(b, s.rad, s.lw, lc); } p.alpha = keep;
    }
    fn shift(&self, d: f32) { let mut r = self.r.get(); r.y += d; self.r.set(r); for k in &self.kids { k.shift(d); } }
    pub fn bar(&self, p: &mut Paint, r: R, id: u64) {
        let Some(sc) = p.u.sc.get(&id) else { return }; let (full, view, y) = (sc.full, sc.view, sc.y); p.u.scrolls.push((r.and(&p.clip), id)); if full <= view + 1.0 { return; }
        let h = (view * view / full).max(34.0); let top = r.y + 3.0 + (view - h - 6.0) * y / (full - view); let hot = R::new(r.right() - 11.0, r.y, 11.0, r.h); let bid = id ^ 0x5bd1; let over = p.u.hovers.contains(&bid) || p.u.down == bid; let t = p.tween(bid, 1, if over { 1.0 } else { 0.0 }, 140.0);
        let w = 3.0 + 3.0 * t; p.fill(R::new(r.right() - 4.0 - w, top, w, h), w / 2.0, th().fill2.mix(th().label3, t)); p.u.hits.push(Hit { r: hot.and(&p.clip), full: hot, id: bid, act: Rc::new(Act { bar: Some(id), track: true, ..Default::default() }) });
    }
    pub fn rect(&self) -> R { self.r.get() }
}
/// a column that keeps children with a greatest width in its middle
pub const CENTRED: C = C(1);

#[derive(Default)] pub struct Sc { pub y: f32, pub to: f32, pub view: f32, pub full: f32, pub used: bool }
pub struct Tw { from: f32, to: f32, t0: f64, ms: f32, used: bool }
#[derive(Clone)] pub struct Hit { pub r: R, pub full: R, pub id: u64, pub act: Rc<Act> }
/// what the window remembers between frames: places, movement, the mouse, the text being typed
#[derive(Default)]
pub struct Ui {
    pub w: f32, pub h: f32, pub mx: f32, pub my: f32, pub inside: bool, pub hovers: Vec<u64>, pub down: u64, pub focus: u64, pub ring: bool, pub now: f64, pub moving: bool, pub wake: f64, pub still: bool,
    pub sc: HashMap<u64, Sc>, pub tw: HashMap<(u64, u8), Tw>, pub hits: Vec<Hit>, pub stops: Vec<u64>, pub scrolls: Vec<(R, u64)>, pub items: Vec<Item>, pub edit: Option<super::edit::Edit>, pub fields: Vec<super::edit::Place>, pub active: bool,
    /// a field that gets the caret as soon as it is there
    pub want: u64,
}
impl Ui {
    /// for lists with rows of one height: which of them can be seen
    pub fn span(&self, key: &str, n: usize, row: f32, before: f32) -> (usize, usize) { let (y, v) = self.sc.get(&hash(key)).map_or((0.0, self.h), |s| (s.y, s.view.max(100.0))); let a = (((y - before) / row).floor().max(0.0) as usize).saturating_sub(3); (a.min(n), (a + (v / row) as usize + 8).min(n)) }
    pub fn over(&self, key: &str) -> bool { self.hovers.contains(&hash(key)) }
    /// draw again at this time
    pub fn wake_at(&mut self, t: f64) { if self.wake == 0.0 || t < self.wake { self.wake = t; } }
    pub fn clean(&mut self) { self.sc.retain(|_, s| std::mem::take(&mut s.used)); self.tw.retain(|_, t| std::mem::take(&mut t.used)); }
}

pub struct Paint<'a> { pub g: &'a mut Gfx, pub u: &'a mut Ui, pub out: Vec<Item>, pub clip: R, pub alpha: f32 }
impl Paint<'_> {
    pub fn push(&mut self, b: R, cmd: Cmd) { let b = b.and(&self.clip); if !b.empty() { self.out.push(Item { b, clip: self.clip, cmd }); } }
    pub fn fill(&mut self, r: R, rad: f32, c: C) { let c = c.a(self.alpha); if c.alpha() > 0.0 { self.push(r, Cmd::Fill { r, rad, ink: Ink::One(c) }); } }
    pub fn ink(&mut self, r: R, rad: f32, ink: Ink) { self.push(r, Cmd::Fill { r, rad, ink }); }
    pub fn line(&mut self, r: R, rad: f32, w: f32, c: C) { let c = c.a(self.alpha); if c.alpha() > 0.0 { self.push(r, Cmd::Line { r, rad, w, c }); } }
    pub fn text(&mut self, t: &Spec, r: R, c: C) -> (f32, f32) { if t.s.is_empty() { return (0.0, 0.0); } let (k, w, h) = self.g.text(t, r.w.max(1.0)); let mut r = r; if t.lines == 1 && t.align > 0 { r.x += (r.w - w).max(0.0) * t.align as f32 / 2.0; } let b = R::new(r.x - 2.0, r.y - 2.0, w.max(1.0) + 4.0, h + 4.0); let c = c.a(self.alpha); self.push(b, Cmd::Text { key: k, x: r.x, y: r.y, c }); (w, h) }
    /// a short text at a point; align 0 left, 1 centre, 2 right; the point is the middle of its height
    pub fn say(&mut self, s: &str, size: f32, weight: u16, font: F, x: f32, y: f32, align: u8, c: C) -> f32 { let mut t = Spec::new(s); t.size = size; t.weight = weight; t.font = font; t.lh = 1.3; let (_, w, h) = self.g.text(&t, WIDE); self.text(&t, R::new(x - w * align as f32 / 2.0, y - h / 2.0, w + 2.0, h), c); w }
    pub fn icon(&mut self, n: &'static str, r: R, c: C) { let c = c.a(self.alpha); self.push(R::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), Cmd::Icon { n, r, c, w: 1.7, solid: false }); }
    pub fn path(&mut self, pts: Vec<(f32, f32)>, c: C, w: f32, smooth: bool, fill: Option<(f32, Ink)>, dash: bool) {
        if pts.len() < 2 { return; } let (mut a, mut b, mut d, mut e) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN); for q in &pts { a = a.min(q.0); b = b.min(q.1); d = d.max(q.0); e = e.max(q.1); } if let Some(f) = &fill { e = e.max(f.0); b = b.min(f.0); } self.push(R::new(a - w, b - w, d - a + 2.0 * w, e - b + 2.0 * w), Cmd::Path { p: Rc::new(pts), c: c.a(self.alpha), w, smooth, fill, dash });
    }
    pub fn arc(&mut self, x: f32, y: f32, rad: f32, from: f32, to: f32, w: f32, c: C) { let e = rad + w; if to - from > 0.001 { self.push(R::new(x - e, y - e, 2.0 * e, 2.0 * e), Cmd::Arc { x, y, rad, from, to, w, c: c.a(self.alpha) }); } }
    /// a value that moves to its new place instead of jumping there. ms < 0: with a little swing at the end
    pub fn tween(&mut self, id: u64, what: u8, to: f32, ms: f32) -> f32 {
        let now = self.u.now; let still = self.u.still; let t = self.u.tw.entry((id, what)).or_insert(Tw { from: to, to, t0: 0.0, ms, used: true }); t.used = true; let at = |t: &Tw| { let k = ((now - t.t0) as f32 / t.ms.abs()).clamp(0.0, 1.0); let e = if t.ms < 0.0 { let c = 1.4f32; let q = k - 1.0; 1.0 + (c + 1.0) * q * q * q + c * q * q } else { 1.0 - (1.0 - k).powi(3) }; (if k >= 1.0 { t.to } else { t.from + (t.to - t.from) * e }, k >= 1.0) };
        if t.to != to { let (v, _) = at(t); t.from = v; t.to = to; t.t0 = now; t.ms = ms; if still { t.from = to; } } let (v, done) = at(t); if !done && !still { self.u.moving = true; } v
    }
    /// 0 to 1 from the moment when this part is there for the first time
    pub fn enter(&mut self, id: u64, ms: f32) -> f32 { let now = self.u.now; let still = self.u.still; let t = self.u.tw.entry((id, 200)).or_insert(Tw { from: 0.0, to: 1.0, t0: now, ms, used: true }); t.used = true; let k = ((now - t.t0) as f32 / ms).clamp(0.0, 1.0); if still || k >= 1.0 { return 1.0; } self.u.moving = true; 1.0 - (1.0 - k).powi(3) }
    /// time for something that turns as long as it is shown
    pub fn turn(&mut self, ms: f64) -> f32 { if self.u.still { return 0.0; } self.u.moving = true; ((self.u.now % ms) / ms) as f32 }
}
