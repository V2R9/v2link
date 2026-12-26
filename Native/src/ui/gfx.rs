//! Drawing. Direct2D with its own processor renderer into a plain picture in memory: no graphics driver is loaded, which alone
//! would take more memory than the whole program. A frame is a list of things to draw; only what differs from the list before
//! is drawn again, so a changed number costs as much as that number.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;
use windows::core::{w, Interface, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct R { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
impl R {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> R { R { x, y, w, h } }
    pub fn right(&self) -> f32 { self.x + self.w }
    pub fn bottom(&self) -> f32 { self.y + self.h }
    pub fn cx(&self) -> f32 { self.x + self.w / 2.0 }
    pub fn cy(&self) -> f32 { self.y + self.h / 2.0 }
    pub fn has(&self, x: f32, y: f32) -> bool { x >= self.x && y >= self.y && x < self.right() && y < self.bottom() }
    pub fn inset(&self, d: f32) -> R { R::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0)) }
    pub fn and(&self, o: &R) -> R { let (x, y) = (self.x.max(o.x), self.y.max(o.y)); R::new(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0)) }
    pub fn or(&self, o: &R) -> R { if self.empty() { return *o; } if o.empty() { return *self; } let (x, y) = (self.x.min(o.x), self.y.min(o.y)); R::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y) }
    pub fn empty(&self) -> bool { self.w <= 0.0 || self.h <= 0.0 }
    pub fn meets(&self, o: &R) -> bool { self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom() }
    fn f(&self) -> D2D_RECT_F { D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() } }
}

/// a colour: 0xAARRGGBB
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
pub struct C(pub u32);
pub const NONE: C = C(0);
impl C {
    pub const fn rgb(v: u32) -> C { C(0xFF00_0000 | v) }
    pub const fn rgba(v: u32, a: u32) -> C { C(a << 24 | v) }
    pub fn alpha(self) -> f32 { (self.0 >> 24) as f32 / 255.0 }
    /// more see-through
    pub fn a(self, k: f32) -> C { C(((self.alpha() * k * 255.0).round() as u32).min(255) << 24 | self.0 & 0xFF_FFFF) }
    pub fn mix(self, o: C, t: f32) -> C {
        if t <= 0.0 { return self; } if t >= 1.0 { return o; } let (a, b) = (self.alpha(), o.alpha()); let al = a + (b - a) * t; if al <= 0.0 { return NONE; }
        let ch = |s: u32| { let (x, y) = ((self.0 >> s & 255) as f32 * a, (o.0 >> s & 255) as f32 * b); ((x + (y - x) * t) / al).round().min(255.0) as u32 }; C(((al * 255.0).round() as u32) << 24 | ch(16) << 16 | ch(8) << 8 | ch(0))
    }
    fn f(self) -> D2D1_COLOR_F { D2D1_COLOR_F { r: (self.0 >> 16 & 255) as f32 / 255.0, g: (self.0 >> 8 & 255) as f32 / 255.0, b: (self.0 & 255) as f32 / 255.0, a: self.alpha() } }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum F { Text, Disp, Mono }
#[derive(Clone, PartialEq, Debug)]
pub struct Spec { pub s: String, pub font: F, pub size: f32, pub weight: u16, pub lh: f32, pub lines: u16, pub align: u8, pub line: u8, pub rich: Option<(C, u16)> }
impl Spec {
    /// lines: 1 = one line that ends with "…", 0 = as many as it takes. align: 0 left, 1 centre, 2 right. line: 1 under, 2 through
    pub fn new(s: impl Into<String>) -> Spec { Spec { s: s.into(), font: F::Text, size: 13.0, weight: 400, lh: 1.42, lines: 1, align: 0, line: 0, rich: None } }
    fn key(&self, w: f32) -> u64 { let mut h = Fnv(0xcbf2_9ce4_8422_2325); (&self.s, self.font, self.size.to_bits(), self.weight, self.lh.to_bits(), self.lines, self.align, self.line, self.rich).hash(&mut h); w.to_bits().hash(&mut h); h.0 }
}
pub struct Fnv(pub u64);
impl Hasher for Fnv { fn finish(&self) -> u64 { self.0 } fn write(&mut self, b: &[u8]) { for x in b { self.0 = (self.0 ^ *x as u64).wrapping_mul(0x100_0000_01b3); } } }
pub fn hash(t: impl Hash) -> u64 { let mut h = Fnv(0xcbf2_9ce4_8422_2325); t.hash(&mut h); h.0 | 1 }

/// a picture: rows of blue, green, red, alpha (already multiplied)
pub struct Pixels { pub w: u32, pub h: u32, pub d: Vec<u8> }
impl PartialEq for Pixels { fn eq(&self, o: &Self) -> bool { std::ptr::eq(self, o) } }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ink { One(C), Down(C, C, f32, f32), Across(C, C, f32, f32), Round { x: f32, y: f32, rx: f32, ry: f32, a: C, at: f32, b: C, c: C } }
#[derive(Clone, PartialEq)]
pub enum Cmd {
    Fill { r: R, rad: f32, ink: Ink },
    Line { r: R, rad: f32, w: f32, c: C },
    Text { key: u64, x: f32, y: f32, c: C },
    Icon { n: &'static str, r: R, c: C, w: f32, solid: bool },
    Img { p: Arc<Pixels>, r: R, rad: f32, alpha: f32 },
    /// lines through points; smooth: curves. fill: down to this height
    Path { p: Rc<Vec<(f32, f32)>>, c: C, w: f32, smooth: bool, fill: Option<(f32, Ink)>, dash: bool },
    Arc { x: f32, y: f32, rad: f32, from: f32, to: f32, w: f32, c: C },
    /// a one-colour picture that takes the colour c
    Mask { p: Arc<Pixels>, r: R, c: C },
}
#[derive(Clone, PartialEq)]
pub struct Item { pub b: R, pub clip: R, pub cmd: Cmd }

struct Laid { l: IDWriteTextLayout, w: f32, h: f32, used: u32 }
struct Font { f: IDWriteTextFormat, asc: f32, tall: f32, dots: IDWriteInlineObject }
pub struct Gfx {
    d2: ID2D1Factory, dw: IDWriteFactory, rt: ID2D1DCRenderTarget, brush: ID2D1SolidColorBrush, round: ID2D1StrokeStyle, dash: ID2D1StrokeStyle,
    dc: HDC, bmp: HBITMAP, old: HGDIOBJ, pub pw: i32, pub ph: i32, pub scale: f32,
    fonts: HashMap<(F, u32, u16), Font>, texts: HashMap<u64, Laid>, icons: HashMap<&'static str, ID2D1PathGeometry>, imgs: HashMap<usize, (ID2D1Bitmap, u32)>, frame: u32, names: [&'static str; 3],
}
const WIDE: f32 = 100_000.0;
fn v2(x: f32, y: f32) -> Vector2 { Vector2 { x, y } }
fn mat(k: f32, x: f32, y: f32) -> Matrix3x2 { Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: x, m32: y } }

impl Gfx {
    pub fn new() -> windows::core::Result<Gfx> {
        unsafe {
            let d2: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?; let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let rt = d2.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE }, ..Default::default() })?;
            let cap = |dash: D2D1_DASH_STYLE| D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 4.0, dashStyle: dash, dashOffset: 0.0 };
            let (round, dash) = (d2.CreateStrokeStyle(&cap(D2D1_DASH_STYLE_SOLID), None)?, d2.CreateStrokeStyle(&cap(D2D1_DASH_STYLE_CUSTOM), Some(&[2.0, 4.0]))?);
            let brush = rt.CreateSolidColorBrush(&C::rgb(0).f(), None)?; rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let mut all = None; dw.GetSystemFontCollection(&mut all, false)?; let all = all.unwrap(); let has = |n: PCWSTR| { let (mut i, mut ok) = (0, BOOL(0)); all.FindFamilyName(n, &mut i, &mut ok).is_ok() && ok.as_bool() };
            let names = [if has(w!("Segoe UI Variable Text")) { "Segoe UI Variable Text" } else { "Segoe UI" }, if has(w!("Bahnschrift")) { "Bahnschrift" } else { "Segoe UI" }, if has(w!("Cascadia Mono")) { "Cascadia Mono" } else { "Consolas" }];
            Ok(Gfx { d2, dw, rt, brush, round, dash, dc: CreateCompatibleDC(None), bmp: HBITMAP::default(), old: HGDIOBJ::default(), pw: 0, ph: 0, scale: 1.0, fonts: HashMap::new(), texts: HashMap::new(), icons: HashMap::new(), imgs: HashMap::new(), frame: 0, names })
        }
    }
    /// the picture in memory gets the size of the window
    pub fn resize(&mut self, w: i32, h: i32, scale: f32) {
        self.scale = scale; if (w, h) == (self.pw, self.ph) && !self.bmp.is_invalid() { return; }
        unsafe {
            self.free(); let (w, h) = (w.max(1), h.max(1));
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0 as u32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut(); if let Ok(b) = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) { self.bmp = b; self.old = SelectObject(self.dc, b.into()); self.pw = w; self.ph = h; }
        }
    }
    fn free(&mut self) { unsafe { if !self.bmp.is_invalid() { SelectObject(self.dc, self.old); let _ = DeleteObject(self.bmp.into()); self.bmp = HBITMAP::default(); self.pw = 0; self.ph = 0; } } }
    pub fn dc(&self) -> HDC { self.dc }
    /// what the window shows, for tests: width, height, rows of blue, green, red, –
    pub fn pixels(&self) -> Option<(u32, u32, Vec<u8>)> { if self.bmp.is_invalid() { return None; } unsafe { let mut b = BITMAP::default(); if GetObjectW(self.bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as *mut _)) == 0 { return None; } let _ = GdiFlush(); Some((self.pw as u32, self.ph as u32, std::slice::from_raw_parts(b.bmBits as *const u8, (self.pw * self.ph * 4) as usize).to_vec())) } }

    fn font(&mut self, f: F, size: f32, weight: u16) -> &Font {
        let (dw, names) = (&self.dw, &self.names);
        self.fonts.entry((f, size.to_bits(), weight)).or_insert_with(|| unsafe {
            let name: Vec<u16> = names[f as usize].encode_utf16().chain([0]).collect();
            let t = dw.CreateTextFormat(PCWSTR(name.as_ptr()), None, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us")).unwrap();
            let l = dw.CreateTextLayout(&[65, 103], &t, WIDE, WIDE).unwrap(); let mut m = [DWRITE_LINE_METRICS::default()]; let mut n = 0; let _ = l.GetLineMetrics(Some(&mut m), &mut n); let dots = dw.CreateEllipsisTrimmingSign(&t).unwrap();
            Font { asc: m[0].baseline, tall: m[0].height, f: t, dots }
        })
    }
    pub fn layout(&mut self, t: &Spec, maxw: f32) -> IDWriteTextLayout { let k = self.text(t, maxw).0; self.texts[&k].l.clone() }
    /// measures a text; the number is its place in the store → (number, width, height)
    pub fn text(&mut self, t: &Spec, maxw: f32) -> (u64, f32, f32) {
        let one = t.lines == 1; let frame = self.frame; let full = t.key(WIDE);
        let hit = |s: &mut Self, k: u64| s.texts.get_mut(&k).map(|x| { x.used = frame; (k, x.w, x.h) });
        if maxw >= WIDE || one || t.align == 0 { let r = match hit(self, full) { Some(r) => r, None => self.make(t, WIDE, full) }; if maxw >= WIDE || r.1 <= maxw + 0.6 && (one || t.align == 0) { return r; } }
        let w = maxw.max(1.0).floor(); let k = t.key(w); match hit(self, k) { Some(r) => r, None => self.make(t, w, k) }
    }
    fn make(&mut self, t: &Spec, w: f32, k: u64) -> (u64, f32, f32) {
        unsafe {
            let (mut plain, mut bold) = (String::new(), vec![]); // *important* words in a text
            if t.rich.is_some() { let mut at = 0u32; let mut open = None; for (i, part) in t.s.split('*').enumerate() { if i > 0 { match open.take() { Some(s) => bold.push((s, at)), None => open = Some(at) } } plain.push_str(part); at += part.encode_utf16().count() as u32; } }
            let u: Vec<u16> = if t.rich.is_some() { plain.encode_utf16().collect() } else { t.s.encode_utf16().collect() }; let lh = (t.lh * t.size).round(); let f = self.font(t.font, t.size, t.weight); let (asc, tall, tf, dots) = (f.asc, f.tall, f.f.clone(), f.dots.clone());
            let h = if t.lines > 0 { lh * t.lines as f32 + 1.0 } else { WIDE }; let l = self.dw.CreateTextLayout(&u, &tf, w, h).unwrap();
            let _ = l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, lh, ((lh - tall) / 2.0 + asc).round()); let all = DWRITE_TEXT_RANGE { startPosition: 0, length: u.len() as u32 };
            let _ = l.SetWordWrapping(if t.lines == 1 { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_EMERGENCY_BREAK });
            if t.lines > 0 { let _ = l.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &dots); }
            if t.line == 1 { let _ = l.SetUnderline(true, all); } if t.line == 2 { let _ = l.SetStrikethrough(true, all); }
            if let Some((c, wt)) = t.rich { if let Ok(b) = self.rt.CreateSolidColorBrush(&c.f(), None) { for (s, e) in bold { let r = DWRITE_TEXT_RANGE { startPosition: s, length: e - s }; let _ = l.SetFontWeight(DWRITE_FONT_WEIGHT(wt as i32), r); let _ = l.SetDrawingEffect(&b, r); } } }
            let one = t.lines == 1; let mut m = DWRITE_TEXT_METRICS::default(); let _ = l.GetMetrics(&mut m); let tw = if t.lines == 1 { m.widthIncludingTrailingWhitespace } else { m.width }.min(w);
            if t.align > 0 && w < WIDE && !one { let _ = l.SetTextAlignment(if t.align == 1 { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_TRAILING }); }
            let r = (k, if t.align > 0 && w < WIDE && !one { w } else { tw.ceil() }, lh * m.lineCount.max(1).min(if t.lines == 0 { u32::MAX } else { t.lines as u32 }) as f32);
            self.texts.insert(k, Laid { l, w: r.1, h: r.2, used: self.frame }); r
        }
    }
    pub fn size_of(&self, key: u64) -> (f32, f32) { self.texts.get(&key).map_or((0.0, 0.0), |t| (t.w, t.h)) }
    /// a new frame begins: texts and pictures that nobody used for a while are let go
    pub fn next(&mut self) { self.frame += 1; if self.frame % 64 == 0 { let f = self.frame; self.texts.retain(|_, t| f - t.used < 128); self.imgs.retain(|_, t| f - t.1 < 400); } }
    /// other colours: texts with bold words have them inside
    pub fn forget(&mut self) { self.texts.clear(); }
    /// the window went away: nothing is kept
    pub fn rest(&mut self) { self.free(); self.texts.clear(); self.fonts.clear(); self.imgs.clear(); self.icons.clear(); }

    fn paint(&self, c: C) -> &ID2D1SolidColorBrush { unsafe { self.brush.SetColor(&c.f()); } &self.brush }
    fn ink(&self, i: &Ink) -> Option<ID2D1Brush> {
        unsafe {
            let stop = |p: f32, c: C| D2D1_GRADIENT_STOP { position: p, color: c.f() }; let line = |a: C, b: C, p: Vector2, q: Vector2| { let s = self.rt.CreateGradientStopCollection(&[stop(0.0, a), stop(1.0, b)], D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?; self.rt.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: p, endPoint: q }, None, &s).ok()?.cast().ok() };
            match *i {
                Ink::One(c) => self.paint(c).cast().ok(), Ink::Down(a, b, y0, y1) => line(a, b, v2(0.0, y0), v2(0.0, y1)), Ink::Across(a, b, x0, x1) => line(a, b, v2(x0, 0.0), v2(x1, 0.0)),
                Ink::Round { x, y, rx, ry, a, at, b, c } => { let s = self.rt.CreateGradientStopCollection(&[stop(0.0, a), stop(at, b), stop(1.0, c)], D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?; self.rt.CreateRadialGradientBrush(&D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: v2(x, y), gradientOriginOffset: Vector2::default(), radiusX: rx, radiusY: ry }, None, &s).ok()?.cast().ok() }
            }
        }
    }
    fn bitmap(&mut self, p: &Arc<Pixels>, alpha_only: bool) -> Option<ID2D1Bitmap> {
        let k = Arc::as_ptr(p) as usize | alpha_only as usize; let f = self.frame; if let Some(b) = self.imgs.get_mut(&k) { b.1 = f; return Some(b.0.clone()); }
        let fmt = if alpha_only { DXGI_FORMAT_A8_UNORM } else { DXGI_FORMAT_B8G8R8A8_UNORM }; let step = if alpha_only { 1 } else { 4 };
        let b = unsafe { self.rt.CreateBitmap(D2D_SIZE_U { width: p.w, height: p.h }, Some(p.d.as_ptr() as *const _), p.w * step, &D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: fmt, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0 }).ok()? }; self.imgs.insert(k, (b.clone(), f)); Some(b)
    }
    fn icon(&mut self, n: &'static str) -> Option<ID2D1PathGeometry> { if let Some(g) = self.icons.get(n) { return Some(g.clone()); } let d = super::icons::ICONS.iter().find(|x| x.0 == n)?.1; let g = svg(&self.d2, d)?; self.icons.insert(n, g.clone()); Some(g) }

    /// draws what lies in these areas (in window units) again
    pub fn draw(&mut self, items: &[Item], areas: &[R]) {
        if self.bmp.is_invalid() { return; } let rt = self.rt.clone(); let s = self.scale;
        unsafe {
            if rt.BindDC(self.dc, &RECT { left: 0, top: 0, right: self.pw, bottom: self.ph }).is_err() { return; } rt.SetDpi(96.0 * s, 96.0 * s); rt.BeginDraw(); let (one, base) = (mat(1.0, 0.0, 0.0), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            for area in areas {
                rt.PushAxisAlignedClip(&area.f(), D2D1_ANTIALIAS_MODE_ALIASED); let mut clip: Option<R> = None;
                for it in items.iter().filter(|i| i.b.meets(area)) {
                    if clip != Some(it.clip) { if clip.is_some() { rt.PopAxisAlignedClip(); } rt.PushAxisAlignedClip(&it.clip.f(), D2D1_ANTIALIAS_MODE_ALIASED); clip = Some(it.clip); }
                    match &it.cmd {
                        Cmd::Fill { r, rad, ink } => { let grad; let br: ID2D1Brush = match ink { Ink::One(c) => self.paint(*c).cast().unwrap(), g => match self.ink(g) { Some(b) => { grad = b; grad } None => continue } }; if *rad > 0.0 { let q = rad.min(r.w / 2.0).min(r.h / 2.0); rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.f(), radiusX: q, radiusY: q }, &br); } else { rt.FillRectangle(&r.f(), &br); } }
                        Cmd::Line { r, rad, w, c } => { let i = r.inset(w / 2.0); let b = self.paint(*c); if *rad > 0.0 { let q = (rad - w / 2.0).min(i.w / 2.0).min(i.h / 2.0).max(0.0); rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: i.f(), radiusX: q, radiusY: q }, b, *w, None); } else { rt.DrawRectangle(&i.f(), b, *w, None); } }
                        Cmd::Text { key, x, y, c } => if let Some(t) = self.texts.get(key) { rt.DrawTextLayout(v2(*x, *y), &t.l, self.paint(*c), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT); },
                        Cmd::Icon { n, r, c, w, solid } => if let Some(g) = self.icon(n) { let k = r.w / 24.0; rt.SetTransform(&mat(k, r.x, r.y)); let b = self.paint(*c); if *solid { rt.FillGeometry(&g, b, None); } else { rt.DrawGeometry(&g, b, *w, &self.round); } rt.SetTransform(&one); },
                        Cmd::Img { p, r, rad, alpha } => if let Some(b) = self.bitmap(p, false) {
                            let src = cover(p, r); if *rad > 0.0 { if let Ok(br) = rt.CreateBitmapBrush(&b, Some(&D2D1_BITMAP_BRUSH_PROPERTIES { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR }), None) { let k = r.w / src.w; br.SetTransform(&mat(k, r.x - src.x * k, r.y - src.y * k)); br.SetOpacity(*alpha); rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.f(), radiusX: *rad, radiusY: *rad }, &br); } }
                            else { rt.DrawBitmap(&b, Some(&r.f()), *alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, Some(&src.f())); }
                        },
                        Cmd::Path { p, c, w, smooth, fill, dash } => self.path(&rt, p, *c, *w, *smooth, fill, *dash),
                        Cmd::Arc { x, y, rad, from, to, w, c } => if let Some(g) = arc(&self.d2, *x, *y, *rad, *from, *to) { rt.DrawGeometry(&g, self.paint(*c), *w, &self.round); },
                        Cmd::Mask { p, r, c } => if let Some(b) = self.bitmap(p, true) { let src = cover(p, r); rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED); rt.FillOpacityMask(&b, self.paint(*c), D2D1_OPACITY_MASK_CONTENT_GRAPHICS, Some(&r.f()), Some(&src.f())); rt.SetAntialiasMode(base); },
                    }
                }
                if clip.is_some() { rt.PopAxisAlignedClip(); } rt.PopAxisAlignedClip();
            }
            let _ = rt.EndDraw(None, None);
        }
    }
    unsafe fn path(&self, rt: &ID2D1DCRenderTarget, p: &[(f32, f32)], c: C, w: f32, smooth: bool, fill: &Option<(f32, Ink)>, dash: bool) {
        if p.len() < 2 { return; } let v = |q: (f32, f32)| v2(q.0, q.1);
        // a curve that never goes above or below its points
        let n = p.len(); let d: Vec<f32> = (1..n).map(|i| { let w = p[i].0 - p[i - 1].0; if w.abs() < 0.001 { 0.0 } else { (p[i].1 - p[i - 1].1) / w } }).collect(); let m: Vec<f32> = (0..n).map(|i| if i == 0 { d[0] } else if i == n - 1 { d[n - 2] } else if d[i - 1] * d[i] <= 0.0 { 0.0 } else { 2.0 * d[i - 1] * d[i] / (d[i - 1] + d[i]) }).collect();
        let run = |s: &ID2D1GeometrySink| for i in 1..n { let (a, b) = (p[i - 1], p[i]); if smooth { let w = (b.0 - a.0) / 3.0; s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v2(a.0 + w, a.1 + m[i - 1] * w), point2: v2(b.0 - w, b.1 - m[i] * w), point3: v(b) }); } else { s.AddLine(v(b)); } };
        if let Some((base, ink)) = fill { if let (Ok(g), Some(b)) = (self.d2.CreatePathGeometry(), self.ink(ink)) { if let Ok(s) = g.Open() { s.BeginFigure(v2(p[0].0, *base), D2D1_FIGURE_BEGIN_FILLED); s.AddLine(v(p[0])); run(&s); s.AddLine(v2(p[p.len() - 1].0, *base)); s.EndFigure(D2D1_FIGURE_END_CLOSED); let _ = s.Close(); rt.FillGeometry(&g, &b, None); } } }
        if w > 0.0 { if let Ok(g) = self.d2.CreatePathGeometry() { if let Ok(s) = g.Open() { s.BeginFigure(v(p[0]), D2D1_FIGURE_BEGIN_HOLLOW); run(&s); s.EndFigure(D2D1_FIGURE_END_OPEN); let _ = s.Close(); rt.DrawGeometry(&g, self.paint(c), w, if dash { &self.dash } else { &self.round }); } } }
    }
}
impl Drop for Gfx { fn drop(&mut self) { self.free(); unsafe { let _ = DeleteDC(self.dc); } } }
/// the middle part of a picture that fills the place without stretching it
fn cover(p: &Pixels, r: &R) -> R { let (w, h) = (p.w as f32, p.h as f32); if r.w * h > r.h * w { let k = w * r.h / r.w; R::new(0.0, (h - k) / 2.0, w, k) } else { let k = h * r.w / r.h; R::new((w - k) / 2.0, 0.0, k, h) } }
fn arc(d2: &ID2D1Factory, x: f32, y: f32, rad: f32, from: f32, to: f32) -> Option<ID2D1PathGeometry> {
    unsafe {
        let g = d2.CreatePathGeometry().ok()?; let s = g.Open().ok()?; let at = |a: f32| v2(x + rad * a.cos(), y + rad * a.sin()); let half = (from + to) / 2.0; s.BeginFigure(at(from), D2D1_FIGURE_BEGIN_HOLLOW);
        for e in [half, to] { s.AddArc(&D2D1_ARC_SEGMENT { point: at(e), size: D2D_SIZE_F { width: rad, height: rad }, rotationAngle: 0.0, sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE, arcSize: if (to - from) / 2.0 > std::f32::consts::PI { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL } }); } s.EndFigure(D2D1_FIGURE_END_OPEN); s.Close().ok()?; Some(g)
    }
}
/// the path of an SVG file ("@dx dy" at the beginning moves it)
fn svg(d2: &ID2D1Factory, d: &str) -> Option<ID2D1PathGeometry> {
    let b = d.as_bytes(); let mut i = 0; let (mut mx, mut my) = (0.0, 0.0);
    let num = |i: &mut usize| -> f32 { while *i < b.len() && (b[*i] == b' ' || b[*i] == b',') { *i += 1; } let s = *i; let mut dot = false; while *i < b.len() { match b[*i] { b'-' if *i == s => {} b'.' if !dot => dot = true, b'0'..=b'9' => {} _ => break } *i += 1; } d[s..*i].parse().unwrap_or(0.0) };
    unsafe {
        let g = d2.CreatePathGeometry().ok()?; let s = g.Open().ok()?; let (mut x, mut y, mut sx, mut sy, mut open, mut cmd) = (0f32, 0f32, 0f32, 0f32, false, b'M'); let (mut lx, mut ly) = (0f32, 0f32);
        if b.first() == Some(&b'@') { i = 1; mx = num(&mut i); my = num(&mut i); }
        while i < b.len() {
            while i < b.len() && (b[i] == b' ' || b[i] == b',') { i += 1; } if i >= b.len() { break; } if b[i].is_ascii_alphabetic() { cmd = b[i]; i += 1; }
            let rel = cmd.is_ascii_lowercase(); let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) }; let v = |x: f32, y: f32| v2(x + mx, y + my); let smooth = matches!(cmd, b'C' | b'c' | b'S' | b's');
            match cmd.to_ascii_uppercase() {
                b'M' => { if open { s.EndFigure(D2D1_FIGURE_END_OPEN); } x = ox + num(&mut i); y = oy + num(&mut i); sx = x; sy = y; s.BeginFigure(v(x, y), D2D1_FIGURE_BEGIN_FILLED); open = true; cmd = if rel { b'l' } else { b'L' }; }
                b'Z' => { if open { s.EndFigure(D2D1_FIGURE_END_CLOSED); open = false; } x = sx; y = sy; while i < b.len() && b[i] == b' ' { i += 1; } if i < b.len() && !b[i].is_ascii_alphabetic() { break; } }
                k => {
                    if !open { s.BeginFigure(v(x, y), D2D1_FIGURE_BEGIN_FILLED); open = true; }
                    match k {
                        b'L' => { x = ox + num(&mut i); y = oy + num(&mut i); s.AddLine(v(x, y)); } b'H' => { x = ox + num(&mut i); s.AddLine(v(x, y)); } b'V' => { y = oy + num(&mut i); s.AddLine(v(x, y)); }
                        b'C' | b'S' => { let (ax, ay) = if k == b'C' { (ox + num(&mut i), oy + num(&mut i)) } else { (2.0 * x - lx, 2.0 * y - ly) }; let (bx, by) = (ox + num(&mut i), oy + num(&mut i)); x = ox + num(&mut i); y = oy + num(&mut i); s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(ax, ay), point2: v(bx, by), point3: v(x, y) }); lx = bx; ly = by; }
                        b'A' => { let (rx, ry, rot, big, sweep) = (num(&mut i), num(&mut i), num(&mut i), num(&mut i), num(&mut i)); x = ox + num(&mut i); y = oy + num(&mut i); s.AddArc(&D2D1_ARC_SEGMENT { point: v(x, y), size: D2D_SIZE_F { width: rx, height: ry }, rotationAngle: rot, sweepDirection: if sweep > 0.0 { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE }, arcSize: if big > 0.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL } }); }
                        _ => return None,
                    }
                }
            }
            if !smooth { lx = x; ly = y; }
        }
        if open { s.EndFigure(D2D1_FIGURE_END_OPEN); } s.Close().ok()?; Some(g)
    }
}

/// which areas of the window differ between two frames
pub fn changes(old: &[Item], new: &[Item]) -> Vec<R> {
    let a = old.iter().zip(new).take_while(|(x, y)| x == y).count(); let e = old[a..].iter().rev().zip(new[a..].iter().rev()).take_while(|(x, y)| x == y).count(); let (o, n) = (&old[a..old.len() - e], &new[a..new.len() - e]); let mut l: Vec<R> = vec![];
    let mut add = |r: R| { if r.empty() { return; } let mut r = R::new(r.x.floor() - 1.0, r.y.floor() - 1.0, r.w.ceil() + 3.0, r.h.ceil() + 3.0); while let Some(i) = l.iter().position(|q| { let u = q.or(&r); q.meets(&r) || u.w * u.h < (q.w * q.h + r.w * r.h) * 1.25 }) { r = l.swap_remove(i).or(&r); } l.push(r); if l.len() > 12 { let u = l.drain(..).fold(R::default(), |x, y| x.or(&y)); l.push(u); } };
    // things keep their order, so the next equal one is close by
    let mut j = 0; for x in o { match n[j..].iter().take(400).position(|y| y == x) { Some(k) => { for y in &n[j..j + k] { add(y.b); } j += k + 1; } None => add(x.b) } } for y in &n[j..] { add(y.b); } l
}
