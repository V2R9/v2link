//! Windows' own windows for opening and saving files.
use super::sys::{from_wide, wide};
use std::path::PathBuf;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::UI::Controls::Dialogs::*;
/// "Config files|*.txt;*.json|All files|*.*"
fn ask(filter: &str, name: &str, save: bool) -> Option<PathBuf> {
    let f: Vec<u16> = filter.replace('|', "\0").encode_utf16().chain([0, 0]).collect(); let mut b = vec![0u16; 4096]; let n = wide(name); b[..n.len()].copy_from_slice(&n); let ext = wide(filter.rsplit_once("*.").map_or("", |x| x.1).split([';', '|']).next().unwrap());
    let mut o = OPENFILENAMEW { lStructSize: size_of::<OPENFILENAMEW>() as u32, hwndOwner: crate::win::hwnd(), lpstrFilter: PCWSTR(f.as_ptr()), lpstrFile: PWSTR(b.as_mut_ptr()), nMaxFile: 4096, lpstrDefExt: PCWSTR(ext.as_ptr()), Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_HIDEREADONLY | if save { OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST } else { OFN_FILEMUSTEXIST }, ..Default::default() };
    let ok = unsafe { if save { GetSaveFileNameW(&mut o) } else { GetOpenFileNameW(&mut o) } }.as_bool(); ok.then(|| PathBuf::from(from_wide(&b)))
}
/// (worker thread) the file that was chosen
pub fn open(filter: &str) -> Option<PathBuf> { ask(filter, "", false) }
pub fn open_text(filter: &str) -> Option<String> { let p = open(filter)?; if std::fs::metadata(&p).ok()?.len() > 20_000_000 { return None; } let b = std::fs::read(&p).ok()?; Some(if b.starts_with(&[0xff, 0xfe]) { String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string() }) }
pub fn save_text(filter: &str, name: &str, text: &str) -> Option<Result<PathBuf, String>> { let p = ask(filter, name, true)?; Some(std::fs::write(&p, text).map(|_| p).map_err(|e| e.to_string())) }
