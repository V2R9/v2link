//! Typing: one field at a time has the caret. Selecting, undo, the clipboard and words work like everywhere in Windows.
use super::gfx::*;
use super::node::*;
use super::theme::th;
use crate::app::App;
use windows::core::BOOL;
use windows::Win32::Graphics::DirectWrite::*;

pub struct Edit { pub id: u64, pub s: Vec<u16>, pub caret: usize, pub anchor: usize, pub sx: f32, pub at: f64, sent: String, first: String, undo: Vec<(Vec<u16>, usize)>, redo: Vec<(Vec<u16>, usize)>, typed: f64, reveal: bool, want_x: Option<f32> }
/// where a field was drawn, and what it does
#[derive(Clone)]
pub struct Place { pub id: u64, pub r: R, pub spec: Spec, pub multi: bool, pub secret: bool, pub locked: bool, pub on: Option<HS>, pub done: Option<HS>, pub enter: Option<H>, pub value: String, pub shift: f32 }
fn utf(s: &str) -> Vec<u16> { s.encode_utf16().collect() }
fn back(v: &[u16]) -> String { String::from_utf16_lossy(v) }
fn low(c: u16) -> bool { (0xDC00..0xE000).contains(&c) }
/// what sticks to the letter before it: marks, joiners, the second half of a sign
fn sticks(c: u16) -> bool { low(c) || (0x300..0x370).contains(&c) || (0x64B..0x660).contains(&c) || c == 0xFE0F || c == 0x200D }
fn word(c: u16) -> bool { char::from_u32(c as u32).map_or(true, |c| c.is_alphanumeric() || c == '_') }

impl Edit {
    pub fn new(p: &Place, all: bool) -> Edit { let s = utf(&p.value); let n = s.len(); Edit { id: p.id, caret: n, anchor: if all { 0 } else { n }, s, sx: 0.0, at: 0.0, sent: p.value.clone(), first: p.value.clone(), undo: vec![], redo: vec![], typed: 0.0, reveal: true, want_x: None } }
    fn sel(&self) -> (usize, usize) { (self.caret.min(self.anchor), self.caret.max(self.anchor)) }
    fn shown(&self, secret: bool) -> String { if secret { "•".repeat(self.s.len()) } else { back(&self.s) } }
    fn left(&self, i: usize, by_word: bool) -> usize { let mut i = i; if i == 0 { return 0; } i -= 1; while i > 0 && sticks(self.s[i]) { i -= 1; } if by_word { while i > 0 && !word(self.s[i]) { i -= 1; } while i > 0 && word(self.s[i - 1]) { i -= 1; } } i }
    fn right(&self, i: usize, by_word: bool) -> usize { let n = self.s.len(); let mut i = i; if i >= n { return n; } i += 1; while i < n && sticks(self.s[i]) { i += 1; } if by_word { while i < n && word(self.s[i]) { i += 1; } while i < n && !word(self.s[i]) { i += 1; } } i }
    fn go(&mut self, i: usize, keep: bool) { self.caret = i.min(self.s.len()); if !keep { self.anchor = self.caret; } self.reveal = true; self.want_x = None; }
    fn put(&mut self, new: &[u16], now: f64) { if now - self.typed > 700.0 || new.len() != 1 || self.undo.is_empty() { self.undo.push((self.s.clone(), self.caret)); if self.undo.len() > 100 { self.undo.remove(0); } } self.typed = now; self.redo.clear(); let (a, b) = self.sel(); self.s.splice(a..b, new.iter().copied()); self.go(a + new.len(), false); }
    pub fn all(&mut self) { self.anchor = 0; self.caret = self.s.len(); }
    pub fn picked(&self) -> String { let (a, b) = self.sel(); back(&self.s[a..b]) }
}
fn spec_of(p: &Place, e: &Edit) -> Spec { let mut t = p.spec.clone(); t.s = e.shown(p.secret); t }
fn width(p: &Place) -> f32 { if p.multi { p.r.w } else { WIDE } }
fn at(l: &IDWriteTextLayout, i: usize) -> (f32, f32, f32) { let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default()); unsafe { let _ = l.HitTestTextPosition(i as u32, false, &mut x, &mut y, &mut m); } (x, y, m.height) }
fn index(l: &IDWriteTextLayout, x: f32, y: f32) -> usize { let (mut tr, mut ins, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default()); unsafe { let _ = l.HitTestPoint(x, y, &mut tr, &mut ins, &mut m); } m.textPosition as usize + if tr.as_bool() { m.length as usize } else { 0 } }

pub fn paint(p: &mut Paint, node: &Node, i: &InputSpec, r: R, id: u64, f: Flags) {
    let pad = &node.s.pad; let mut t = Spec::new(""); t.font = i.font; t.size = i.size; t.lh = if i.multi { 1.5 } else { 1.4 }; t.lines = if i.multi { 0 } else { 1 }; let lh = (t.lh * t.size).round();
    let c = R::new(r.x + pad[3], if i.multi { r.y + pad[0] } else { r.y + ((r.h - lh) / 2.0).round() }, (r.w - pad[1] - pad[3]).max(4.0), if i.multi { (r.h - pad[0] - pad[2]).max(lh) } else { lh });
    let mine = p.u.edit.as_ref().map_or(false, |e| e.id == id); let mut off = 0.0;
    let place = Place { id, r: c, spec: t.clone(), multi: i.multi, secret: i.secret, locked: i.locked, on: i.on.clone(), done: i.done.clone(), enter: i.enter.clone(), value: i.value.clone(), shift: 0.0 };
    if mine && node.s.line != NONE { p.line(R::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0), node.s.rad + 2.0, 3.0, th().accent.a(0.16)); p.line(r, node.s.rad, 1.0, th().accent.a(0.6)); }
    let keep = p.clip; p.clip = keep.and(&R::new(c.x - 1.0, r.y, c.w + 2.0, r.h));
    if mine {
        let mut e = p.u.edit.take().unwrap(); if e.sent != i.value { e.s = utf(&i.value); e.sent = i.value.clone(); let n = e.s.len(); e.caret = e.caret.min(n); if !i.locked { e.caret = n; } e.anchor = e.caret; e.reveal = true; }
        t.s = e.shown(i.secret); let l = p.g.layout(&t, if i.multi { c.w } else { WIDE }); let (_, tw, thh) = p.g.text(&t, if i.multi { c.w } else { WIDE }); let (cx, cy, ch) = at(&l, e.caret);
        if i.multi { let sc = p.u.sc.entry(id).or_default(); sc.used = true; sc.view = c.h; sc.full = thh; let max = (thh - c.h).max(0.0); if e.reveal { if cy < sc.to { sc.to = cy; } if cy + ch > sc.to + c.h { sc.to = cy + ch - c.h; } } sc.to = sc.to.clamp(0.0, max); sc.y = sc.y.clamp(0.0, max); off = sc.y; }
        else { if e.reveal { if cx - e.sx > c.w - 2.0 { e.sx = cx - c.w + 2.0; } if cx < e.sx { e.sx = cx; } } e.sx = e.sx.clamp(0.0, (tw + 2.0 - c.w).max(0.0)); }
        e.reveal = false; let free = if i.right && !i.multi { (c.w - tw - 2.0).max(0.0) } else { 0.0 }; let (ox, oy) = (c.x + free - e.sx, c.y - off); let (a, b) = e.sel();
        if a != b { let mut m = vec![DWRITE_HIT_TEST_METRICS::default(); 400]; let mut n = 0; unsafe { let _ = l.HitTestTextRange(a as u32, (b - a) as u32, ox, oy, Some(&mut m), &mut n); } for q in m.iter().take(n as usize) { p.fill(R::new(q.left, q.top, q.width.max(if i.multi { 4.0 } else { 0.0 }), q.height), 0.0, th().accent.a(0.28)); } }
        let tone = th().label; p.text(&t, R::new(ox, oy, if i.multi { c.w } else { WIDE }, thh), tone);
        if p.u.active && !i.locked { let phase = (p.u.now - e.at) % 1060.0; if phase < 530.0 { p.fill(R::new((ox + cx).round(), oy + cy + 1.0, 1.0, ch - 2.0), 0.0, th().label); } let next = p.u.now + if phase < 530.0 { 531.0 - phase } else { 1061.0 - phase }; p.u.wake_at(next); }
        if e.s.is_empty() { t.s = i.hint.clone(); if i.right { t.align = 2; } p.text(&t, c, th().label3); } p.u.fields.push(Place { shift: ox - c.x, ..place }); p.u.edit = Some(e);
    } else {
        let empty = i.value.is_empty(); t.s = if empty { i.hint.clone() } else if i.secret { "•".repeat(i.value.chars().count()) } else { i.value.clone() }; if i.right { t.align = 2; }
        if i.multi && !empty { let (_, _, h) = p.g.text(&t, c.w); let sc = p.u.sc.entry(id).or_default(); sc.used = true; sc.view = c.h; sc.full = h; let max = (h - c.h).max(0.0); sc.to = sc.to.clamp(0.0, max); sc.y = sc.y.clamp(0.0, max); off = sc.y; }
        p.text(&t, R::new(c.x, c.y - off, c.w, c.h), if empty { th().label3 } else { th().label }); p.u.fields.push(place);
    }
    p.clip = keep; if i.multi { node.bar(p, R::new(r.x, r.y + 2.0, r.w - 1.0, r.h - 4.0), id); }
    p.u.hits.push(Hit { r: r.and(&p.clip), full: r, id, act: std::rc::Rc::new(Act { text: true, off: f.off, menu: Some(std::sync::Arc::new(|a: &mut App| a.edit_menu())), ..Default::default() }) }); p.u.stops.push(id);
}

/// something was pressed over a field; clicks: 1 puts the caret, 2 takes the word, 3 everything
pub fn press(g: &mut Gfx, u: &mut Ui, id: u64, x: f32, y: f32, clicks: u8, keep: bool) {
    let Some(p) = u.fields.iter().find(|p| p.id == id).cloned() else { return }; if u.edit.as_ref().map_or(true, |e| e.id != id) { u.edit = Some(Edit::new(&p, false)); } let now = u.now; let scy = if p.multi { u.sc.get(&id).map_or(0.0, |s| s.y) } else { 0.0 }; let e = u.edit.as_mut().unwrap(); e.at = now;
    let l = g.layout(&spec_of(&p, e), width(&p)); let i = index(&l, x - p.r.x - p.shift, if p.multi { y - p.r.y + scy } else { 4.0 }).min(e.s.len());
    match clicks { 1 => e.go(i, keep), 2 => { let (mut a, mut b) = (i, i); while a > 0 && word(e.s[a - 1]) { a -= 1; } while b < e.s.len() && word(e.s[b]) { b += 1; } e.anchor = a; e.caret = b; } _ => e.all() }
}
pub fn drag(g: &mut Gfx, u: &mut Ui, x: f32, y: f32) { let Some(id) = u.edit.as_ref().map(|e| e.id) else { return }; let Some(p) = u.fields.iter().find(|p| p.id == id).cloned() else { return }; let scy = if p.multi { u.sc.get(&id).map_or(0.0, |s| s.y) } else { 0.0 }; let e = u.edit.as_mut().unwrap(); let l = g.layout(&spec_of(&p, e), width(&p)); let i = index(&l, x - p.r.x - p.shift, if p.multi { y - p.r.y + scy } else { 4.0 }); e.go(i, true); }

pub enum Did { No, Moved, Changed(HS, String), Enter(H), Leave }
/// a key for the field that has the caret
pub fn key(g: &mut Gfx, u: &mut Ui, vk: i32, ctrl: bool, shift: bool) -> Did {
    let Some(id) = u.edit.as_ref().map(|e| e.id) else { return Did::No }; let Some(p) = u.fields.iter().find(|p| p.id == id).cloned() else { return Did::No }; let now = u.now; let e = u.edit.as_mut().unwrap(); e.at = now; let (a, b) = e.sel(); let some = a != b; let mut changed = false; let free = !p.locked;
    match vk {
        0x25 => { let i = if some && !shift { a } else { e.left(e.caret, ctrl) }; e.go(i, shift) } 0x27 => { let i = if some && !shift { b } else { e.right(e.caret, ctrl) }; e.go(i, shift) }
        0x26 | 0x28 | 0x24 | 0x23 | 0x21 | 0x22 => {
            let n = e.s.len(); if ctrl || !p.multi && (vk == 0x24 || vk == 0x23) { if vk == 0x24 { e.go(0, shift) } else if vk == 0x23 { e.go(n, shift) } return Did::Moved; } if !p.multi { return Did::No; }
            let l = g.layout(&spec_of(&p, e), p.r.w); let (x, y, h) = at(&l, e.caret); let x0 = e.want_x.unwrap_or(x); let (nx, ny) = match vk { 0x26 => (x0, y - h / 2.0), 0x28 => (x0, y + h * 1.5), 0x24 => (-1.0, y + h / 2.0), 0x23 => (1e6, y + h / 2.0), 0x21 => (x0, y - p.r.h), _ => (x0, y + p.r.h) }; let i = index(&l, nx, ny.max(0.0)); e.go(i, shift); if vk != 0x24 && vk != 0x23 { e.want_x = Some(x0); }
        }
        0x08 if free => { if !some { let i = e.left(e.caret, ctrl); if low(e.s.get(e.caret.wrapping_sub(1)).copied().unwrap_or(0)) || ctrl { e.anchor = i; } else if e.caret > 0 { e.anchor = e.caret - 1; } } if e.sel().0 != e.sel().1 { e.put(&[], now); changed = true; } }
        0x2E if free => { if !some { e.anchor = e.right(e.caret, ctrl); } if e.sel().0 != e.sel().1 { e.put(&[], now); changed = true; } }
        0x41 if ctrl => e.all(), 0x43 | 0x58 if ctrl => { if some && !p.secret { crate::win::copy(&e.picked()); if vk == 0x58 && free { e.put(&[], now); changed = true; } } }
        0x56 if ctrl && free => { let mut t = crate::win::clipboard(); if !p.multi { t = t.trim_end_matches(['\r', '\n']).replace(['\r', '\n'], " "); } else { t = t.replace("\r\n", "\n"); } if !t.is_empty() { e.put(&utf(&t), now); changed = true; } }
        0x5A | 0x59 if ctrl && free => { let back = vk == 0x5A && !shift; let (from, to) = if back { (&mut e.undo, &mut e.redo) } else { (&mut e.redo, &mut e.undo) }; if let Some((s, c)) = from.pop() { to.push((e.s.clone(), e.caret)); e.s = s; e.go(c, false); e.typed = 0.0; changed = true; } }
        0x0D => { if p.multi && !ctrl && free { e.put(&[10], now); changed = true; } else if let Some(f) = p.done.clone() { let t = back(&e.s); e.first = t.clone(); e.sent = t.clone(); return Did::Changed(f, t); } else { return p.enter.clone().map_or(Did::Moved, Did::Enter); } }
        0x1B => return Did::Leave, 0x09 => return Did::No, _ => return if ctrl { Did::No } else { Did::Moved },
    }
    if changed { tell(u, &p) } else { Did::Moved }
}
fn tell(u: &mut Ui, p: &Place) -> Did { let Some(on) = p.on.clone() else { return Did::Moved }; let e = u.edit.as_mut().unwrap(); e.sent = back(&e.s); Did::Changed(on, e.sent.clone()) }
/// the typing is over: what has to be told about it
pub fn finish(u: &mut Ui) -> Option<(HS, String)> { let e = u.edit.take()?; let p = u.fields.iter().find(|p| p.id == e.id)?; let t = back(&e.s); if t == e.first { return None; } Some((p.done.clone()?, t)) }
pub fn typed(u: &mut Ui, c: u16) -> Did { if c < 32 || c == 127 { return Did::No; } let Some(id) = u.edit.as_ref().map(|e| e.id) else { return Did::No }; let Some(p) = u.fields.iter().find(|p| p.id == id).cloned() else { return Did::No }; if p.locked { return Did::No; } let now = u.now; let e = u.edit.as_mut().unwrap(); e.at = now; e.put(&[c], now); if (0xD800..0xDC00).contains(&c) { return Did::Moved; } tell(u, &p) }
