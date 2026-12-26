//! Graphite and silver. Colour is kept for meaning: green = protected, blue = download, magenta = upload, amber = attention, red = blocked.
use super::gfx::C;
use std::cell::Cell;

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool, pub bg: C, pub bg2: C, pub card: C, pub card2: C, pub card3: C, pub fill: C, pub fill2: C, pub sep: C, pub line: C, pub line2: C, pub label: C, pub label2: C, pub label3: C, pub green: C, pub red: C, pub orange: C, pub blue: C, pub purple: C, pub down: C, pub up: C,
    pub shade: C, pub dim: C, pub glass: C, pub thumb: C, pub knob: C, pub accent: C, pub on_accent: C, pub on_green: C, pub on_red: C,
}
const LIGHT: Theme = Theme {
    dark: false, bg: C::rgb(0xeef0f2), bg2: C::rgb(0xe6e9ec), card: C::rgb(0xffffff), card2: C::rgb(0xf5f6f8), card3: C::rgb(0xe9ecef), fill: C::rgba(0x10141a, 14), fill2: C::rgba(0x10141a, 31), sep: C::rgba(0x10141a, 22), line: C::rgba(0x10141a, 26), line2: C::rgba(0x10141a, 46),
    label: C::rgb(0x14171b), label2: C::rgb(0x59616c), label3: C::rgb(0x98a0ab), green: C::rgb(0x0c9660), red: C::rgb(0xd13b3b), orange: C::rgb(0xb06a00), blue: C::rgb(0x2868d8), purple: C::rgb(0x7048e0), down: C::rgb(0x2868d8), up: C::rgb(0xb8327f), shade: C::rgba(0xffffff, 0), dim: C::rgba(0x181c22, 71), glass: C::rgb(0xfcfcfd), thumb: C::rgb(0xffffff), knob: C::rgb(0xffffff),
    accent: C::rgb(0x1c2026), on_accent: C::rgb(0xffffff), on_green: C::rgb(0xffffff), on_red: C::rgb(0xffffff),
};
const DARK: Theme = Theme {
    dark: true, bg: C::rgb(0x0b0c0e), bg2: C::rgb(0x0e1012), card: C::rgb(0x131518), card2: C::rgb(0x1a1d21), card3: C::rgb(0x23272d), fill: C::rgba(0xffffff, 15), fill2: C::rgba(0xffffff, 33), sep: C::rgba(0xffffff, 15), line: C::rgba(0xffffff, 19), line2: C::rgba(0xffffff, 38),
    label: C::rgb(0xeceef1), label2: C::rgb(0x99a1ac), label3: C::rgb(0x616975), green: C::rgb(0x3ddc97), red: C::rgb(0xff6b6b), orange: C::rgb(0xf2b84b), blue: C::rgb(0x6fa8ff), purple: C::rgb(0xa78bfa), down: C::rgb(0x4b8ef5), up: C::rgb(0xcf5aa6), shade: C::rgba(0xffffff, 7), dim: C::rgba(0x040506, 148), glass: C::rgb(0x1a1d21), thumb: C::rgb(0x2b3037), knob: C::rgb(0xc3c9d1),
    accent: C::rgb(0xe7eaef), on_accent: C::rgb(0x121417), on_green: C::rgb(0x06170f), on_red: C::rgb(0x1a0b0b),
};
pub const ACCENTS: [(&str, u32, u32); 6] = [("", 0x1c2026, 0xe7eaef), ("blue", 0x2868d8, 0x7db1ff), ("green", 0x0c9660, 0x4be3a2), ("violet", 0x7048e0, 0xb7a0ff), ("amber", 0xa86400, 0xf5c264), ("rose", 0xc93a72, 0xff9dbb)];
thread_local! { static T: Cell<Theme> = const { Cell::new(DARK) }; }
pub fn th() -> Theme { T.with(|t| t.get()) }
pub fn set(dark: bool, accent: &str) { let mut t = if dark { DARK } else { LIGHT }; if let Some(a) = ACCENTS.iter().find(|a| a.0 == accent && !accent.is_empty()) { t.accent = C::rgb(if dark { a.2 } else { a.1 }); if dark { t.on_accent = C::rgb(0x0e1013); } } T.with(|c| c.set(t)); }
