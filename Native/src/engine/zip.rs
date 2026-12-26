//! Reading .zip files.
use crate::logic::parser::Res;
/// (name, content) of every file that is wanted
pub fn read(z: &[u8], want: impl Fn(&str) -> bool) -> Res<Vec<(String, Vec<u8>)>> {
    let bad = || "The archive is damaged".to_string(); let n2 = |i: usize| z.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize); let n4 = |i: usize| z.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let e = (0..z.len().saturating_sub(21)).rev().take(66_000).find(|i| z[*i..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?; let (count, mut at) = (n2(e + 10).ok_or_else(bad)?, n4(e + 16).ok_or_else(bad)?); let mut out = vec![];
    for _ in 0..count {
        if !z.get(at..).map_or(false, |x| x.starts_with(b"PK\x01\x02")) { return Err(bad()); } let g = |o: usize| n2(at + o).ok_or_else(bad); let (method, packed, size, nl, el, cl, head) = (g(10)?, n4(at + 20).ok_or_else(bad)?, n4(at + 24).ok_or_else(bad)?, g(28)?, g(30)?, g(32)?, n4(at + 42).ok_or_else(bad)?); let name = String::from_utf8_lossy(z.get(at + 46..at + 46 + nl).ok_or_else(bad)?).replace('\\', "/"); at += 46 + nl + el + cl; if !want(&name) { continue; }
        let s = head + 30 + n2(head + 26).ok_or_else(bad)? + n2(head + 28).ok_or_else(bad)?; let d = z.get(s..s + packed).ok_or_else(bad)?; let d = match method { 0 => d.to_vec(), 8 => miniz_oxide::inflate::decompress_to_vec_with_limit(d, size.max(1)).map_err(|_| bad())?, _ => return Err(bad()) }; if d.len() != size { return Err(bad()); } out.push((name, d));
    }
    Ok(out)
}
