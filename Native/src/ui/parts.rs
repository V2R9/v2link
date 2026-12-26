//! Buttons, switches, lists, menus: the parts every page is made of.
use super::gfx::*;
use super::node::*;
use super::theme::th;
use crate::app::App;
use crate::{col, kids, over, row};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)] pub enum B { Filled, Tint, Gray, Danger, Ok }
fn button(kids: Vec<Node>, k: B, small: bool) -> Node {
    let t = th(); let n = Node::new(K::Row, kids).al(Al::Mid).ju(Ju::Mid).gap(7.0).fix(); let n = if small { n.h(27.0).pad2(0.0, 11.0).rad(8.0) } else { n.h(32.0).pad2(0.0, 14.0).rad(9.0) };
    match k { B::Filled => n.bg(t.accent).fg(t.on_accent).hover(t.accent.mix(t.card, 0.13)), B::Tint => n.bg(t.fill).line(t.line).fg(t.label).hover(t.fill2), B::Gray => n.bg(t.fill).line(t.line).fg(t.label2).hover(t.fill2).hover_fg(t.label), B::Danger => n.bg(t.red).fg(t.on_red).hover(t.red.mix(t.card, 0.13)), B::Ok => n.bg(t.green).fg(t.on_green).hover(t.green.mix(t.card, 0.13)) }
}
pub fn btn(l: &str, k: B, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { btn_h(l, k, Arc::new(f)) }
fn btn_h(l: &str, k: B, f: H) -> Node { button(kids![text(l).px(12.5).wt(600).fix()], k, false).key(&format!("btn/{l}")).on_h(f) }
pub fn small(l: &str, k: B, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { small_h(l, k, Arc::new(f)) }
fn small_h(l: &str, k: B, f: H) -> Node { button(kids![text(l).px(12.0).wt(600).fix()], k, true).on_h(f) }
pub fn btn_i(i: &'static str, l: &str, k: B, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { btn_i_h(i, l, k, Arc::new(f)) }
fn btn_i_h(i: &'static str, l: &str, k: B, f: H) -> Node { button(kids![icon(i).size(15.0), text(l).px(12.5).wt(600).fix()], k, false).on_h(f) }
pub fn icon_btn(i: &'static str, tip: &str, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { icon_btn_h(i, tip, Arc::new(f)) }
fn icon_btn_h(i: &'static str, tip: &str, f: H) -> Node { let t = th(); over![icon(i).size(16.0)].al(Al::Mid).size(32.0).rad(9.0).bg(t.fill).line(t.line).fg(t.label2).hover(t.fill2).hover_fg(t.label).tip(tip).on_h(f) }
pub fn mini(i: &'static str, tip: &str, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { mini_h(i, tip, Arc::new(f)) }
fn mini_h(i: &'static str, tip: &str, f: H) -> Node { let t = th(); over![icon(i).size(15.0)].al(Al::Mid).size(27.0).rad(8.0).fg(t.label3).hover(t.fill2).hover_fg(t.label).tip(tip).on_h(f) }
pub fn link(l: &str, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { link_h(l, Arc::new(f)) }
fn link_h(l: &str, f: H) -> Node { row![text(l).px(12.5).wt(500).under().fix()].fix().fg(th().label2).hover_fg(th().label).hand().on_h(f) }

pub fn switch(key: &str, on: bool, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { switch_h(key, on, Arc::new(f)) }
fn switch_h(key: &str, on: bool, f: H) -> Node {
    pen(move |p, r, s| { let t = th(); let v = p.tween(s.id, 2, on as i32 as f32, -240.0); let k = v.clamp(0.0, 1.0); p.fill(r, 11.0, t.fill2.mix(t.accent, k)); let w = 16.0 + p.tween(s.id, 3, if s.down { 4.0 } else { 0.0 }, 120.0); p.fill(R::new(r.x + 3.0 + v * (r.w - 6.0 - w), r.y + 3.0, w, 16.0), 8.0, t.knob.mix(t.on_accent, k)); }).w(38.0).h(22.0).rad(11.0).key(key).on_h(f)
}
/// one of a few: the marker slides
pub fn seg(key: &str, list: &[(&str, &str)], cur: &str, small: bool, f: impl Fn(&mut App, &str) + Send + Sync + 'static) -> Node { seg_tips(key, &list.iter().map(|x| (x.0, x.1, "")).collect::<Vec<_>>(), cur, small, false, f) }
pub fn seg_tips(key: &str, list: &[(&str, &str, &str)], cur: &str, small: bool, even: bool, f: impl Fn(&mut App, &str) + Send + Sync + 'static) -> Node { seg_tips_h(key, list, cur, small, even, Arc::new(f)) }
fn seg_tips_h(key: &str, list: &[(&str, &str, &str)], cur: &str, small: bool, even: bool, f: HS) -> Node {
    let t = th(); let at = list.iter().position(|x| x.0 == cur); let id = hash(key); let n = list.len(); let vals: Vec<String> = list.iter().map(|x| x.0.to_string()).collect(); let g = f.clone();
    let cells: Vec<Node> = list.iter().enumerate().map(|(i, (v, l, tip))| { let (f, v) = (f.clone(), v.to_string()); let c = row![text(*l).px(if small { 12.0 } else { 12.5 }).wt(500).mid().fix()].ju(Ju::Mid).pad2(if small { 4.0 } else { 6.0 }, if small { 10.0 } else { 12.0 }).rad(8.0).fg(if at == Some(i) { t.label } else { t.label2 }).hover_fg(t.label).tip(*tip).key(&format!("{key}/{i}")).on(move |a| f(a, &v)); if even { c.share(1.0) } else { c } }).collect();
    // the marker is drawn by a part that knows where the chosen one lies
    let mark = SegMark { id, at }; let mut row = Node::new(K::Row, cells).pad(3.0).rad(10.0).bg(t.fill).key(key); row.mark = 9; row.act().keys = Some(Arc::new(move |a, k| { let i = at.unwrap_or(0); let j = if k == 0x25 || k == 0x26 { (i + n - 1) % n } else { (i + 1) % n }; g(a, &vals[j]) })); row.s.shrink = if even { 1.0 } else { 0.0 }; mark.wrap(row)
}
struct SegMark { id: u64, at: Option<usize> }
impl SegMark {
    fn wrap(self, row: Node) -> Node { let even = row.s.shrink; let (id, at) = (self.id, self.at); let bg = row.s.bg; let mut row = row; row.s.bg = NONE; let inner = std::rc::Rc::new(row); let i2 = inner.clone(); let mut n = Node::new(K::Over, vec![pen(move |p, r, _| { let t = th(); p.fill(r, 10.0, bg); if let Some(c) = at.and_then(|i| i2.kids.get(i)) { let c = c.rect(); let (x, w) = (p.tween(id, 4, c.x - r.x, -260.0), p.tween(id, 5, c.w, 220.0)); let b = R::new(r.x + x, r.y + 3.0, w, r.h - 6.0); p.fill(b, 8.0, t.thumb); p.line(b, 8.0, 1.0, if t.dark { C::rgba(0xffffff, 13) } else { t.line }); } }).abs(0.0, 0.0, 0.0, 0.0), held(inner)]); n.s.shrink = even; n }
}
/// a node that somebody else looks at too
fn held(n: std::rc::Rc<Node>) -> Node { let mut h = Node::new(K::Held(n.clone()), vec![]); h.s.shrink = n.s.shrink; h.s.grow = n.s.grow; h }

/// a value out of a list, shown in a menu
pub fn select(key: &str, list: Vec<(String, String)>, cur: &str, w: f32, f: impl Fn(&mut App, &str) + Send + Sync + 'static) -> Node { select_h(key, list, cur, w, Arc::new(f)) }
fn select_h(key: &str, list: Vec<(String, String)>, cur: &str, w: f32, f: HS) -> Node {
    let t = th(); let name = list.iter().find(|x| x.0 == cur).map(|x| x.1.clone()).unwrap_or_else(|| cur.to_string()); let cur = cur.to_string(); let list = Arc::new(list);
    row![text(name).px(12.5).wt(500).grow(), chevron(t.label2)].gap(6.0).h(30.0).w(w).pad4(0.0, 8.0, 0.0, 11.0).rad(9.0).bg(t.card2).line(t.line).hover_line(t.line2).key(key).on(move |a| {
        let items = list.iter().map(|(v, l)| { if v == "\u{1}" { return MenuItem::head(l.as_str()); } let (f, v2) = (f.clone(), v.clone()); let mut m = MenuItem::new("", l, move |a: &mut App| f(a, &v2)); m.on = Some(*v == cur); m }).collect(); let r = a.at; a.open_menu(R::new(r.x, r.y, r.w, r.h), items, true);
    })
}
fn chevron(c: C) -> Node { pen(move |p, r, _| p.path(vec![(r.x + 3.5, r.cy() - 1.6), (r.cx(), r.cy() + 2.0), (r.right() - 3.5, r.cy() - 1.6)], c, 1.5, false, None, false)).size(14.0) }
pub fn field(key: &str, value: &str, hint: &str, f: impl Fn(&mut App, &str) + Send + Sync + 'static) -> Node { field_h(key, value, hint, Arc::new(f)) }
fn field_h(key: &str, value: &str, hint: &str, f: HS) -> Node {
    let t = th(); Node::new(K::Input(Box::new(InputSpec { value: value.into(), hint: hint.into(), multi: false, secret: false, locked: false, on: Some(f), done: None, enter: None, font: F::Text, size: 13.0, right: false })), vec![]).key(key).h(34.0).pad2(0.0, 11.0).rad(9.0).bg(t.card2).line(t.line).hover_line(t.line2)
}
#[allow(dead_code)]
impl Node {
    fn inp(mut self, f: impl FnOnce(&mut InputSpec)) -> Node { if let K::Input(i) = &mut self.k { f(i); } self }
    pub fn enter(self, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { self.inp(|i| i.enter = Some(Arc::new(f))) }
    /// tells the text only when the typing is over (Enter, or another place was clicked)
    pub fn when_done(self) -> Node { self.inp(|i| i.done = i.on.take()) }
    pub fn area(self, h: f32) -> Node { self.inp(|i| { i.multi = true; i.size = 12.0; i.font = F::Mono }).h(h).pad2(9.0, 12.0) }
    pub fn secret(self) -> Node { self.inp(|i| i.secret = true) }
    pub fn locked(self) -> Node { self.inp(|i| i.locked = true) }
    pub fn typed(self, font: F, size: f32) -> Node { self.inp(|i| { i.font = font; i.size = size }) }
    pub fn ends(self) -> Node { self.inp(|i| i.right = true) }
}
pub fn search(key: &str, value: &str, hint: &str, f: impl Fn(&mut App, &str) + Send + Sync + 'static) -> Node { search_h(key, value, hint, Arc::new(f)) }
fn search_h(key: &str, value: &str, hint: &str, f: HS) -> Node { let has = !value.is_empty(); let g = f.clone(); over![field_h(key, value, hint, f).pad4(0.0, 30.0, 0.0, 34.0), icon("search").size(15.0).fg(th().label3).abs(11.0, 9.5, f32::NAN, f32::NAN), has.then(|| mini("x", "Clear", move |a| g(a, "")).abs(f32::NAN, 3.5, 4.0, f32::NAN))] }
pub fn check(key: &str, label: &str, on: bool, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { check_h(key, label, on, Arc::new(f)) }
fn check_h(key: &str, label: &str, on: bool, f: H) -> Node { let t = th(); row![pen(move |p, r, s| { let t = th(); let v = p.tween(s.id, 6, on as i32 as f32, 140.0); p.fill(r, 5.0, t.card2.mix(t.accent, v)); p.line(r, 5.0, 1.0, t.line2.mix(t.accent, v)); if v > 0.4 { p.icon("check", r.inset(1.5), t.on_accent); } }).size(16.0), text(label).px(12.5).fix()].gap(7.0).fix().fg(t.label2).hover_fg(t.label).key(key).on_h(f) }
pub fn slider(key: &str, v: f32, f: impl Fn(&mut App, f32) + Send + Sync + 'static) -> Node { pen(move |p, r, s| { let t = th(); let y = r.cy(); let x = r.x + 8.0 + (r.w - 16.0) * v; p.fill(R::new(r.x, y - 2.0, r.w, 4.0), 2.0, t.fill2); p.fill(R::new(r.x, y - 2.0, x - r.x, 4.0), 2.0, t.accent); let k = p.tween(s.id, 7, if s.hover || s.down { 1.0 } else { 0.0 }, 120.0); p.fill(R::new(x - 8.0 - k, y - 8.0 - k, 16.0 + 2.0 * k, 16.0 + 2.0 * k), 9.0, t.accent); }).w(170.0).h(22.0).key(key).slide(f) }

pub fn tag(s: &str, c: C) -> Node { text(s.to_uppercase()).px(10.0).wt(600).lh(1.3).fix().fg(c).pad2(3.0, 7.0).rad(6.0).bg(c.a(0.13)) }
pub fn pill(s: &str, c: C) -> Node { text(s).px(11.0).wt(600).lh(1.3).fg(c).pad2(3.0, 7.0).rad(6.0).bg(c.a(0.13)) }
pub fn dot(c: C, ring: bool) -> Node { pen(move |p, r, _| { if ring { p.fill(R::new(r.x - 3.5, r.y - 3.5, r.w + 7.0, r.h + 7.0), 8.0, c.a(0.18)); } p.fill(r, 5.0, c); }).size(8.0) }
pub fn spinner(size: f32) -> Node { pen(move |p, r, _| { let k = p.turn(900.0) * std::f32::consts::TAU; let t = th(); let q = r.w / 2.0 - 1.0; p.arc(r.cx(), r.cy(), q, 0.0, 6.28, 1.8, t.fill2); p.arc(r.cx(), r.cy(), q, k, k + 1.7, 1.8, t.label); }).size(size) }
/// how much of something: 0 to 1
pub fn meter(key: &str, v: f32, c: C, h: f32) -> Node { pen(move |p, r, s| { p.fill(r, h / 2.0, th().fill2); let v = p.tween(s.id, 8, v.clamp(0.0, 1.0), 350.0); if v > 0.001 { p.fill(R::new(r.x, r.y, (r.w * v).max(h), r.h), h / 2.0, c); } }).h(h).key(key).track0() }
impl Node { fn track0(mut self) -> Node { self.act = Some(Box::default()); self } }
pub fn bars(n: usize) -> Node { let t = th(); let c = match n { 1 => t.red, 2 => t.orange, _ => t.green }; pen(move |p, r, _| for (i, h) in [5.0, 8.0, 11.0, 13.0].into_iter().enumerate() { p.fill(R::new(r.x + i as f32 * 5.0, r.bottom() - h, 3.0, h), 1.0, if i < n { c } else { th().fill2 }); }).w(18.0).h(13.0) }

// ---------- cards and rows ----------
pub fn card(kids: Vec<Node>) -> Node { let t = th(); let mut n = Node::new(K::Col, kids).bg(t.card).line(t.line).rad(14.0); n.s.shade = true; n }
pub fn sep(left: f32) -> Node { Node::new(K::Col, vec![]).h(1.0).bg(th().sep).mar(0.0, 0.0, 0.0, left) }
/// rows with fine lines between them
pub fn group(rows: Vec<Node>) -> Node { let mut l = vec![]; for r in rows { if !l.is_empty() { l.push(sep(if r.mark == 1 { 14.0 } else if r.mark == 2 { 46.0 } else { 56.0 })); } l.push(r); } card(l) }
pub fn row_icon(i: &'static str) -> Node { over![icon(i).size(16.0)].al(Al::Mid).size(30.0).rad(9.0).bg(th().fill).fg(th().label2) }
pub fn titles(title: &str, sub: &str) -> Node { col![text(title).wt(500), (!sub.is_empty()).then(|| text(sub).px(12.0).lines(0).fg(th().label2))].gap(1.0).share(1.0) }
/// icon ("" for none), title, second line, and what stands at the end
pub fn item(i: &'static str, title: &str, sub: &str, end: impl Kids) -> Node { let mut v = item_kids(i, title, sub); end.add(&mut v); item_of(i, v) }
fn item_kids(i: &'static str, title: &str, sub: &str) -> Vec<Node> { let mut v = vec![]; if !i.is_empty() { v.push(row_icon(i)); } v.push(titles(title, sub)); v }
fn item_of(i: &'static str, v: Vec<Node>) -> Node { let mut n = Node::new(K::Row, v).al(Al::Mid).gap(12.0).minh(50.0).pad2(8.0, 14.0); if i.is_empty() { n.mark = 1; } n }
/// under a switch: belongs to it
pub fn sub_item(title: &str, sub: &str, end: impl Kids) -> Node { let mut v = vec![titles(title, sub)]; end.add(&mut v); Node::new(K::Row, v).al(Al::Mid).gap(12.0).minh(44.0).pad4(6.0, 14.0, 6.0, 56.0) }
/// a row that can be clicked
pub fn click(n: Node, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { click_h(n, Arc::new(f)) }
fn click_h(mut n: Node, f: H) -> Node { n.s.inset = 4.0; n.s.rad = 10.0; n.hover(th().fill).on_h(f) }
pub fn go_item(i: &'static str, title: &str, sub: &str, value: &str, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { go_item_h(i, title, sub, value, Arc::new(f)) }
fn go_item_h(i: &'static str, title: &str, sub: &str, value: &str, f: H) -> Node { click_h(item(i, title, sub, kids![(!value.is_empty()).then(|| text(value).px(12.5).fg(th().label2).maxw(320.0)), icon("chev").size(14.0).fg(th().label3)]), f) }
pub fn switch_item(i: &'static str, title: &str, sub: &str, key: &str, on: bool, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { switch_item_h(i, title, sub, key, on, Arc::new(f)) }
fn switch_item_h(i: &'static str, title: &str, sub: &str, key: &str, on: bool, f: H) -> Node { let mut n = click_h(item(i, title, sub, switch_h(key, on, f.clone())), f); if on && !i.is_empty() { n.kids[0].s.bg = th().accent; n.kids[0].s.fg = th().on_accent; } n }
/// a card that is one of a few choices
pub fn mode_card(i: &'static str, title: &str, sub: &str, on: bool, key: &str, f: impl Fn(&mut App) + Send + Sync + 'static) -> Node { mode_card_h(i, title, sub, on, key, Arc::new(f)) }
fn mode_card_h(i: &'static str, title: &str, sub: &str, on: bool, key: &str, f: H) -> Node {
    let t = th(); let mark = pen(move |p, r, s| { let t = th(); let v = p.tween(s.id, 41, on as i32 as f32, 200.0); p.line(r, 7.0, 1.5 + 3.0 * v, t.line2.mix(t.accent, v)); }).size(14.0).key(&format!("{key}/mark")); let mut n = col![icon(i).size(22.0).fg(if on { t.accent } else { t.label2 }).mar(0.0, 0.0, 5.0, 0.0), text(title).px(14.0).wt(600).lh(1.3), text(sub).px(12.0).lh(1.45).lines(0).fg(t.label2), mark.abs(f32::NAN, 14.0, 14.0, f32::NAN)].gap(5.0).pad4(14.0, 14.0, 15.0, 14.0).rad(14.0).bg(if on { t.card.mix(C(t.accent.0 | 0xff00_0000), 0.07) } else { t.card }).line(if on { t.accent.a(0.8) } else { t.line }).hover_line(if on { t.accent } else { t.line2 }).key(key).on_h(f); n.kids[0].s.own = Some(Al::Start); n.s.shade = true; n
}
pub fn section(title: &str, note: &str) -> Node { row![text(title).wt(600).fix(), (!note.is_empty()).then(|| text(note).px(12.0).fg(th().label2))].gap(8.0).pad4(0.0, 2.0, 8.0, 2.0).top(24.0) }
pub fn foot(s: &str) -> Node { text(s).rich().px(12.0).lh(1.5).lines(0).fg(th().label2).maxw(620.0).own(Al::Start).mar(8.0, 2.0, 0.0, 2.0) }
pub fn banner(c: C, title: &str, sub: &str, end: impl Kids) -> Node { let t = th(); let mut v = vec![col![text(title).wt(600), (!sub.is_empty()).then(|| text(sub).px(12.5).lines(0).fg(t.label2))].gap(1.0).share(1.0)]; end.add(&mut v); Node::new(K::Row, v).al(Al::Mid).gap(10.0).pad2(12.0, 14.0).rad(13.0).bg(t.card.mix(C(c.0 | 0xff00_0000), 0.09)).line(c.a(0.32)).mar(0.0, 0.0, 12.0, 0.0) }
pub fn empty(i: &'static str, title: &str, sub: &str, end: impl Kids) -> Node { let mut v = kids![icon(i).size(44.0).fg(th().label3).mar(0.0, 0.0, 8.0, 0.0), text(title).disp().px(17.0).wt(600), text(sub).lines(0).mid().fg(th().label2).maxw(440.0)]; let mut e = vec![]; end.add(&mut e); if !e.is_empty() { v.push(Node::new(K::Row, e).gap(8.0).top(12.0)); } Node::new(K::Col, v).al(Al::Mid).gap(4.0).pad2(54.0, 20.0) }
pub fn stat(k: &str, v: &str) -> Node { col![text(k).px(11.5).fg(th().label2), text(v).disp().px(16.0).wt(600).lh(1.3)].gap(2.0) }

// ---------- charts ----------
pub struct Series { pub name: &'static str, pub c: C }
/// one scale for every line, a light wash under the first one, and the values under the mouse. rows: newest last; None: lost
pub fn chart(key: &str, rows: Arc<Vec<[Option<f32>; 2]>>, size: usize, floor: f32, lines: Vec<Series>, format: fn(f32) -> String, step_s: f32) -> Node {
    pen(move |p, r, s| {
        let t = th(); let n = lines.len(); let top = rows.iter().flat_map(|q| q[..n].iter().flatten()).fold(floor, |a, b| a.max(*b)) * 1.12; let max = p.tween(s.id, 9, top, 420.0); let base = r.bottom() - 1.0; let y = |v: f32| base - v / max * (r.h - 18.0); let dx = r.w / (size - 1) as f32; let m = rows.len(); let x = |i: usize| r.right() - (m - 1 - i) as f32 * dx;
        for i in 0..4 { p.fill(R::new(r.x, r.y + (18.0 + (r.h - 19.0) / 3.0 * i as f32).round(), r.w, 1.0), 0.0, t.sep); } p.say(&format(max / 1.12), 11.0, 400, F::Text, r.x, r.y + 7.0, 0, t.label2); let keep = p.clip; p.clip = keep.and(&R::new(r.x, r.y, r.w, r.h));
        for (k, l) in lines.iter().enumerate().rev() { let mut run: Vec<(f32, f32)> = vec![]; let flush = |p: &mut Paint, run: &mut Vec<(f32, f32)>| { let v = std::mem::take(run); p.path(v, l.c, 2.0, true, (k == 0).then(|| (base, Ink::Down(l.c.a(0.15), l.c.a(0.01), r.y + 18.0, base))), false); }; for (i, q) in rows.iter().enumerate() { match q[k] { Some(v) => run.push((x(i), y(v))), None => { flush(p, &mut run); if k == 0 && n == 1 { p.fill(R::new(x(i) - 1.5, base - 9.0, 3.0, 9.0), 0.0, t.red); } } } } flush(p, &mut run); }
        p.clip = keep; if !s.hover || m == 0 { return; } let i = ((m - 1) as f32 - ((r.w - s.mx) / dx).round()).clamp(0.0, (m - 1) as f32) as usize; let px = x(i).max(r.x); p.fill(R::new(px.round(), r.y + 16.0, 1.0, r.h - 17.0), 0.0, t.line2);
        for (k, l) in lines.iter().enumerate() { if let Some(v) = rows[i][k] { let q = y(v); p.fill(R::new(px - 6.0, q - 6.0, 12.0, 12.0), 6.0, t.card); p.fill(R::new(px - 4.0, q - 4.0, 8.0, 8.0), 4.0, l.c); } }
        let ago = (m - 1 - i) as f32 * step_s; let mut say: Vec<(C, String)> = lines.iter().enumerate().map(|(k, l)| (l.c, format!("{}  {}", rows[i][k].map_or("lost".into(), format), l.name))).collect(); say.push((NONE, if ago < 1.0 { "now".into() } else if ago < 120.0 { format!("{ago:.0} s ago") } else { format!("{:.0} min ago", ago / 60.0) })); let w = say.iter().map(|q| q.1.chars().count()).max().unwrap() as f32 * 6.4 + 34.0; let h = say.len() as f32 * 18.0 + 12.0; let bx = if px + 14.0 + w > r.right() { px - 14.0 - w } else { px + 14.0 }; let b = R::new(bx, r.y + 14.0, w, h);
        p.fill(b, 9.0, t.glass); p.line(b, 9.0, 1.0, t.line2); for (j, (c, q)) in say.iter().enumerate() { let y = b.y + 15.0 + j as f32 * 18.0; if *c != NONE { p.fill(R::new(b.x + 11.0, y - 4.0, 8.0, 8.0), 3.0, *c); } p.say(q, 12.0, 500, F::Text, b.x + if *c != NONE { 26.0 } else { 11.0 }, y, 0, if *c != NONE { t.label } else { t.label2 }); }
    }).key(key).track()
}

// ---------- menus, questions, messages ----------
#[derive(Clone)]
pub struct MenuItem { pub icon: &'static str, pub label: String, pub note: String, pub f: Option<H>, pub danger: bool, pub off: bool, pub on: Option<bool>, pub line: bool, pub head: bool }
impl MenuItem {
    pub fn new(icon: &'static str, label: impl Into<String>, f: impl Fn(&mut App) + Send + Sync + 'static) -> MenuItem { MenuItem::of(icon, label.into(), Arc::new(f)) }
    fn of(icon: &'static str, label: String, f: H) -> MenuItem { MenuItem { icon, label, note: String::new(), f: Some(f), danger: false, off: false, on: None, line: false, head: false } }
    pub fn head(label: impl Into<String>) -> MenuItem { MenuItem { icon: "", label: label.into(), note: String::new(), f: None, danger: false, off: false, on: None, line: false, head: true } }
    pub fn danger(mut self) -> MenuItem { self.danger = true; self }
    pub fn note(mut self, s: impl Into<String>) -> MenuItem { self.note = s.into(); self }
    pub fn off(mut self, v: bool) -> MenuItem { self.off = v; self }
    /// a line above it
    pub fn cut(mut self) -> MenuItem { self.line = true; self }
}
pub struct Menu { pub r: R, pub items: Vec<MenuItem>, pub at: i32, pub same: bool }
pub fn menu(m: &Menu, u: &Ui) -> Node {
    let t = th(); let marks = m.items.iter().any(|i| i.on.is_some() || !i.icon.is_empty());
    let rows: Vec<Node> = m.items.iter().enumerate().flat_map(|(n, i)| {
        let mut v = vec![]; if i.line { v.push(sep(8.0).mar(4.0, 8.0, 4.0, 8.0)); } if i.head { v.push(text(i.label.as_str()).px(12.0).fg(t.label2).pad2(5.0, 10.0).maxw(320.0)); return v; } let c = if i.danger { t.red } else { t.label }; let f = i.f.clone();
        let lead = if !i.icon.is_empty() { Some(icon(i.icon).size(15.0).fg(if i.danger { t.red } else { t.label2 })) } else if marks { Some(if i.on == Some(true) { icon("check").size(15.0) } else { space(15.0) }) } else { None };
        let mut r = row![lead, text(i.label.as_str()).fix(), grow().minw(12.0), (!i.note.is_empty()).then(|| text(i.note.as_str()).px(12.0).fix().fg(t.label2))].gap(10.0).pad2(6.0, 10.0).rad(8.0).fg(c).hover(t.fill2).off(i.off).key(&format!("menu/{n}")).on(move |a| { a.menu = None; if let Some(f) = &f { f(a) } }); if m.at == n as i32 { r = r.bg(t.fill2); } v.push(r); v
    }).collect();
    let body = Node::new(K::Col, rows).pad(5.0); let many = m.items.len() as f32 * 31.0 + 10.0; let maxh = (u.h - 16.0).min(420.0); let w = if m.same { m.r.w.max(150.0) } else { 216.0 }; let hh = many.min(maxh); let below = m.r.bottom() + 6.0 + hh <= u.h - 6.0 || m.r.y < u.h / 2.0;
    let y = if below { (m.r.bottom() + if m.same { 5.0 } else { 2.0 }).min(u.h - hh - 8.0) } else { (m.r.y - 5.0 - hh).max(8.0) }; let x = m.r.x.min(u.w - w - 14.0).max(8.0);
    let mut b = scroll("menu", body).maxh(maxh).minw(w).maxw(u.w - x - 8.0).rad(12.0).bg(t.glass).line(t.line2).key("menu-box").abs(x, y, f32::NAN, f32::NAN); b.s.grow = 0.0;
    over![b.shadow()].wall().on(|a| a.menu = None).menu(|a| a.menu = None).key("menu-wall")
}
pub struct Dialog { pub title: String, pub text: String, pub yes: String, pub no: String, pub danger: bool, pub f: Option<H>, pub other: Option<(String, H)> }
pub fn dialog(d: &Dialog) -> Node {
    let t = th(); let f = d.f.clone(); let mut b = kids![grow()]; if !d.no.is_empty() { b.push(btn(&d.no, B::Gray, |a| a.dialog = None)); } if let Some((l, g)) = &d.other { let g = g.clone(); b.push(btn(l, B::Tint, move |a| { a.dialog = None; g(a) })); } b.push(btn(&d.yes, if d.danger { B::Danger } else { B::Filled }, move |a| { a.dialog = None; if let Some(f) = &f { f(a) } }).key("dialog-yes"));
    float("dialog", col![text(d.title.as_str()).disp().px(17.0).wt(600).lh(1.3).lines(3), (!d.text.is_empty()).then(|| scroll("dialog-text", text(d.text.as_str()).lines(0).lh(1.5).fg(t.label2)).maxh(320.0).top(7.0)).map(|mut n| { n.s.grow = 0.0; n }), Node::new(K::Row, b).gap(8.0).top(18.0)].pad(20.0).w(400.0), 18.0)
}
/// a box in the middle of the window, over a dimmed page
pub fn float(key: &str, b: Node, rad: f32) -> Node { let t = th(); over![pen(|p, r, _| p.fill(r, 0.0, th().dim)).abs(0.0, 0.0, 0.0, 0.0), over![b].rad(rad).bg(t.bg2).line(t.line2).shadow().wall().own(Al::Mid).key(key).appear(170.0)].wall() }
pub struct Toast { pub text: String, pub kind: u8, pub until: f64 }
pub fn toast(x: &Toast) -> Node { let t = th(); let c = match x.kind { 1 => t.green, 2 => t.red, _ => t.label3 }; row![dot(c, false), text(x.text.as_str()).px(12.5).wt(500).lines(3).maxw(520.0)].gap(9.0).pad2(10.0, 16.0).rad(12.0).bg(t.glass).line(t.line2).shadow() }

/// the frame of a page: title, a line under it, buttons, and what scrolls
pub fn page(name: &str, title: &str, sub: &str, actions: Vec<Node>, body: Vec<Node>, narrow: bool) -> Node {
    let t = th(); let pad = 26.0; let mut inner = Node::new(K::Col, vec![Node::new(K::Col, body).maxw(if narrow { 900.0 } else { WIDE })]).pad4(2.0, pad, 24.0, pad); inner.s.ring = CENTRED;
    let mut head = row![col![text(title).disp().px(25.0).wt(600).lh(1.15), (!sub.is_empty()).then(|| text(sub).px(12.5).fg(t.label2))].gap(3.0).share(1.0), Node::new(K::Row, actions).gap(8.0).fix()].gap(16.0).pad4(22.0, pad, 14.0, pad); if narrow { head.s.maxw = 900.0 + 2.0 * pad; }
    let mut n = col![head, scroll(&format!("page/{name}"), inner)].key(&format!("page-{name}")).appear(210.0); n.s.ring = CENTRED; n
}
