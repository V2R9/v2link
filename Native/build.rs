//! Puts the icon, the manifest and the version into the finished program: an object file with nothing but Windows resources in it.
use std::{env, fs, path::Path};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="utf-8" standalone="yes"?>
<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="amd64" name="V2Link" type="win32"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware><dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware><heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>
  </windowsSettings></application>
  <dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
</assembly>"#;

fn main() {
    let ico = "../Desktop/assets/v2link.ico"; println!("cargo:rerun-if-changed={ico}"); println!("cargo:rerun-if-changed=build.rs"); let mut res: Vec<(u32, u32, Vec<u8>)> = vec![]; // (type, name, content)
    let b = fs::read(ico).expect("icon"); let n = u16::from_le_bytes([b[4], b[5]]) as usize; let mut list = b[..6].to_vec();
    for i in 0..n { let e = &b[6 + i * 16..22 + i * 16]; let (len, at) = (u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize, u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize); list.extend_from_slice(&e[..12]); list.extend((i as u16 + 1).to_le_bytes()); res.push((3, i as u32 + 1, b[at..at + len].to_vec())); }
    res.push((14, 1, list)); res.push((16, 1, version(&env::var("CARGO_PKG_VERSION").unwrap()))); res.push((24, 1, MANIFEST.as_bytes().to_vec()));
    let f = Path::new(&env::var("OUT_DIR").unwrap()).join("v2link-res.o"); fs::write(&f, object(res)).unwrap(); println!("cargo:rustc-link-arg-bins={}", f.display());
}
/// the version, the way Windows' own compiler writes it
fn version(v: &str) -> Vec<u8> {
    fn w(s: &str) -> Vec<u8> { s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect() } fn pad(b: &mut Vec<u8>) { while b.len() % 4 != 0 { b.push(0); } }
    fn block(key: &str, text: bool, value: &[u8], kids: &[Vec<u8>]) -> Vec<u8> { let mut b = vec![0, 0]; b.extend(((if text { value.len() / 2 } else { value.len() }) as u16).to_le_bytes()); b.extend((text as u16).to_le_bytes()); b.extend(w(key)); pad(&mut b); b.extend_from_slice(value); for k in kids { pad(&mut b); b.extend_from_slice(k); } let n = b.len() as u16; b[..2].copy_from_slice(&n.to_le_bytes()); b }
    let p: Vec<u32> = v.split('.').map(|x| x.parse().unwrap_or(0)).collect(); let (hi, lo) = (p[0] << 16 | p[1], p[2] << 16); let mut f = vec![]; for x in [0xFEEF_04BDu32, 0x1_0000, hi, lo, hi, lo, 0x3F, 0, 0x4_0004, 1, 0, 0, 0] { f.extend(x.to_le_bytes()); }
    let text: Vec<Vec<u8>> = [("CompanyName", "V2Link"), ("FileDescription", "V2Link"), ("FileVersion", v), ("InternalName", "V2Link"), ("LegalCopyright", "MIT License"), ("OriginalFilename", "V2Link.exe"), ("ProductName", "V2Link"), ("ProductVersion", v)].iter().map(|(k, v)| block(k, true, &w(v), &[])).collect();
    block("VS_VERSION_INFO", false, &f, &[block("StringFileInfo", true, &[], &[block("040904b0", true, &[], &text)]), block("VarFileInfo", true, &[], &[block("Translation", false, &0x04B0_0409u32.to_le_bytes(), &[])])])
}
/// one section ".rsrc": three levels of folders (type, name, language), then the contents
fn object(res: Vec<(u32, u32, Vec<u8>)>) -> Vec<u8> {
    let mut kinds: Vec<(u32, Vec<usize>)> = vec![]; for (i, r) in res.iter().enumerate() { match kinds.iter_mut().find(|k| k.0 == r.0) { Some(k) => k.1.push(i), None => kinds.push((r.0, vec![i])) } } kinds.sort();
    let head = |n: usize| { let mut b = vec![0u8; 12]; b.extend(0u16.to_le_bytes()); b.extend((n as u16).to_le_bytes()); b }; let entry = |id: u32, at: u32| [id.to_le_bytes(), at.to_le_bytes()].concat();
    let one = 16 + 8 * kinds.len(); let two: usize = kinds.iter().map(|k| 16 + 8 * k.1.len()).sum(); let three = 24 * res.len(); let leaves = one + two + three; let mut data_at = leaves + 16 * res.len(); let mut places = vec![]; for r in &res { places.push(data_at); data_at += r.2.len().div_ceil(8) * 8; }
    let mut s = head(kinds.len()); let mut at = one; for k in &kinds { s.extend(entry(k.0, at as u32 | 1 << 31)); at += 16 + 8 * k.1.len(); } let mut order = vec![]; for k in &kinds { s.extend(head(k.1.len())); for i in &k.1 { s.extend(entry(res[*i].1, (one + two + 24 * order.len()) as u32 | 1 << 31)); order.push(*i); } } for (n, _) in order.iter().enumerate() { s.extend(head(1)); s.extend(entry(0x409, (leaves + 16 * n) as u32)); }
    let mut fix = vec![]; for i in &order { fix.push(s.len() as u32); s.extend((places[*i] as u32).to_le_bytes()); s.extend((res[*i].2.len() as u32).to_le_bytes()); s.extend([0u8; 8]); } for (i, r) in res.iter().enumerate() { s.resize(places[i], 0); s.extend_from_slice(&r.2); } while s.len() % 8 != 0 { s.push(0); }
    let relocs = 60 + s.len(); let symbols = relocs + 10 * fix.len(); let mut o = 0x8664u16.to_le_bytes().to_vec(); o.extend(1u16.to_le_bytes()); o.extend(0u32.to_le_bytes()); o.extend((symbols as u32).to_le_bytes()); o.extend(1u32.to_le_bytes()); o.extend([0u8; 4]);
    o.extend(b".rsrc\0\0\0"); o.extend([0u8; 8]); o.extend((s.len() as u32).to_le_bytes()); o.extend(60u32.to_le_bytes()); o.extend((relocs as u32).to_le_bytes()); o.extend(0u32.to_le_bytes()); o.extend((fix.len() as u16).to_le_bytes()); o.extend(0u16.to_le_bytes()); o.extend(0x4030_0040u32.to_le_bytes()); o.extend(s);
    for f in fix { o.extend(f.to_le_bytes()); o.extend(0u32.to_le_bytes()); o.extend(3u16.to_le_bytes()); } o.extend(b".rsrc\0\0\0"); o.extend(0u32.to_le_bytes()); o.extend(1u16.to_le_bytes()); o.extend(0u16.to_le_bytes()); o.extend([3, 0]); o.extend(4u32.to_le_bytes()); o
}
