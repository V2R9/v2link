//! The pictures of programs, asked for when they are shown for the first time.
use super::sys::{go, wide};
use crate::ui::gfx::Pixels;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
type Pic = Option<Arc<Pixels>>;
static M: Mutex<Option<HashMap<String, Pic>>> = Mutex::new(None);
static Q: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static C: Condvar = Condvar::new();
/// the picture, or None while it is being fetched (and when there is none)
pub fn get(path: &str) -> Pic {
    let p = path.split('|').next().unwrap(); if !p.contains('\\') { return None; } let mut g = M.lock().unwrap(); let m = g.get_or_insert_default(); if let Some(x) = m.get(p) { return x.clone(); } if m.len() > 900 { m.clear(); } m.insert(p.into(), None); drop(g); static S: OnceLock<()> = OnceLock::new(); S.get_or_init(|| go(work)); Q.lock().unwrap().push_back(p.into()); C.notify_one(); None
}
/// a bigger one: "cover:" and a picture file, or "big:" and a program
pub fn picture(k: &str) -> Pic { let mut g = M.lock().unwrap(); let m = g.get_or_insert_default(); if let Some(x) = m.get(k) { return x.clone(); } m.insert(k.into(), None); drop(g); static S: OnceLock<()> = OnceLock::new(); S.get_or_init(|| go(work)); Q.lock().unwrap().push_back(k.into()); C.notify_one(); None }
/// a picture file in this size, cut to fit
fn cover(p: &str, w: u32, h: u32) -> Pic {
    use windows::Win32::Graphics::Imaging::*; use windows::Win32::System::Com::*; use windows::Win32::Foundation::GENERIC_READ; let n = wide(p); unsafe { (|| -> windows::core::Result<Arc<Pixels>> { let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?; let d = f.CreateDecoderFromFilename(PCWSTR(n.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?; let s = d.GetFrame(0)?; let z = f.CreateBitmapScaler()?; z.Initialize(&s, w, h, WICBitmapInterpolationModeFant)?; let c = f.CreateFormatConverter()?; c.Initialize(&z, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?; let mut b = vec![0u8; (w * h * 4) as usize]; c.CopyPixels(std::ptr::null(), w * 4, &mut b)?; Ok(Arc::new(Pixels { w, h, d: b })) })() }.ok()
}
/// the window went away
pub fn forget() { *M.lock().unwrap() = None; }
fn work() { super::setup::com(|| loop { let p = { let mut q = Q.lock().unwrap(); while q.is_empty() { q = C.wait(q).unwrap(); } q.pop_front().unwrap() }; let i = if let Some(f) = p.strip_prefix("cover:") { cover(f, 200, 284) } else if let Some(f) = p.strip_prefix("big:") { load(f, 96) } else { load(&p, 32) }; if i.is_some() { if let Some(m) = M.lock().unwrap().as_mut() { m.insert(p, i); } if Q.lock().unwrap().is_empty() { crate::win::redraw(); } } }) }
pub fn load(p: &str, size: i32) -> Pic {
    if !Path::new(p).exists() { return None; }
    unsafe { let w = wide(p); let mut f = [0u16; 260]; if w.len() <= 260 { f[..w.len()].copy_from_slice(&w); } let mut h = [HICON::default()]; let n = PrivateExtractIconsW(&f, 0, size, size, Some(&mut h), None, 0); let mut i = h[0]; if n == 0 || n == u32::MAX || i.is_invalid() { let mut s = SHFILEINFOW::default(); if SHGetFileInfoW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut s), size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON) == 0 { return None; } i = s.hIcon; } let r = pixels(i, size); let _ = DestroyIcon(i); r }
}
/// an icon as rows of colours with their transparency
unsafe fn pixels(i: HICON, size: i32) -> Pic {
    let dc = CreateCompatibleDC(None); let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size, biHeight: -size, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() }; let mut bits = std::ptr::null_mut(); let Ok(b) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else { let _ = DeleteDC(dc); return None }; let old = SelectObject(dc, b.into()); let n = (size * size * 4) as usize; let px = std::slice::from_raw_parts_mut(bits as *mut u8, n);
    let _ = DrawIconEx(dc, 0, 0, i, size, size, 0, None, DI_NORMAL); let _ = GdiFlush(); let mut d = px.to_vec(); if !d.chunks(4).any(|c| c[3] != 0) { px.fill(0); let _ = DrawIconEx(dc, 0, 0, i, size, size, 0, None, DI_MASK); let _ = GdiFlush(); for (c, m) in d.chunks_mut(4).zip(px.chunks(4)) { c[3] = if m[0] == 0 { 255 } else { 0 }; if c[3] == 0 { c.fill(0); } } } // an old icon says with a second picture where it is see-through
    SelectObject(dc, old); let _ = DeleteObject(b.into()); let _ = DeleteDC(dc); for c in d.chunks_mut(4) { let a = c[3] as u32; for k in 0..3 { c[k] = c[k].min(a as u8); } } Some(Arc::new(Pixels { w: size as u32, h: size as u32, d }))
}
