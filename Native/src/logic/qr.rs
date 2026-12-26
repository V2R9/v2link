//! QR codes: a text in, a square of dark and light out.
const fn t(s: &str) -> &[u8] { s.as_bytes() }
/// error correction words per block, and number of blocks, for L and M
const EC: [[u8; 40]; 2] = [
    [7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28]];
const BLOCKS: [[u8; 40]; 2] = [
    [1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
    [1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49]];
fn raw(v: usize) -> usize { let mut r = (16 * v + 128) * v + 64; if v >= 2 { let n = v / 7 + 2; r -= (25 * n - 10) * n - 55; if v >= 7 { r -= 36; } } r }
fn words(v: usize, l: usize) -> usize { raw(v) / 8 - EC[l][v - 1] as usize * BLOCKS[l][v - 1] as usize }
fn mul(x: u8, y: u8) -> u8 { let mut z = 0u32; for i in (0..8).rev() { z = z << 1 ^ (z >> 7) * 0x11D; z ^= (y as u32 >> i & 1) * x as u32; } z as u8 }
pub struct Qr { pub size: usize, pub m: Vec<bool> }
impl Qr { pub fn at(&self, x: usize, y: usize) -> bool { self.m[y * self.size + x] } }
/// None: too long
pub fn make(text: &str) -> Option<Qr> {
    let d = t(text); let l = if d.len() > 600 { 0 } else { 1 }; let v = (1..=40).find(|v| 4 + if *v < 10 { 8 } else { 16 } + d.len() * 8 <= words(*v, l) * 8)?; let cap = words(v, l) * 8; let mut bits: Vec<bool> = vec![]; let mut put = |x: usize, n: usize| for i in (0..n).rev() { bits.push(x >> i & 1 == 1); };
    put(4, 4); put(d.len(), if v < 10 { 8 } else { 16 }); for b in d { put(*b as usize, 8); } let end = (cap - bits.len()).min(4); bits.extend(std::iter::repeat_n(false, end)); while bits.len() % 8 != 0 { bits.push(false); } let mut data: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0, |a, b| a << 1 | *b as u8)).collect(); let mut p = 0xEC; while data.len() < cap / 8 { data.push(p); p ^= 0xEC ^ 0x11; }
    // error correction, block by block, then woven together
    let (nb, ne) = (BLOCKS[l][v - 1] as usize, EC[l][v - 1] as usize); let total = raw(v) / 8; let short = nb - total % nb; let len = total / nb; let mut g = vec![0u8; ne]; g[ne - 1] = 1; let mut root = 1u8; for _ in 0..ne { for j in 0..ne { g[j] = mul(g[j], root); if j + 1 < ne { g[j] ^= g[j + 1]; } } root = mul(root, 2); }
    let (mut blocks, mut k) = (vec![], 0); for i in 0..nb { let n = len - ne + (i >= short) as usize; let b = data[k..k + n].to_vec(); k += n; let mut r = vec![0u8; ne]; for x in &b { let f = x ^ r.remove(0); r.push(0); for (a, c) in r.iter_mut().zip(&g) { *a ^= mul(*c, f); } } blocks.push((b, r)); }
    let mut all = vec![]; for i in 0..=len - ne { for (b, _) in &blocks { if let Some(x) = b.get(i) { all.push(*x); } } } for i in 0..ne { for (_, r) in &blocks { all.push(r[i]); } }
    // the fixed parts
    let n = v * 4 + 17; let (mut m, mut fixed) = (vec![false; n * n], vec![false; n * n]); macro_rules! set { ($x:expr, $y:expr, $c:expr) => {{ let i = $y as usize * n + $x as usize; m[i] = $c; fixed[i] = true; }}; } for i in 0..n { set!(6, i, i % 2 == 0); set!(i, 6, i % 2 == 0); }
    for (cx, cy) in [(3i32, 3i32), (n as i32 - 4, 3), (3, n as i32 - 4)] { for dy in -4i32..=4 { for dx in -4i32..=4 { let (x, y) = (cx + dx, cy + dy); if x >= 0 && y >= 0 && x < n as i32 && y < n as i32 { let q = dx.abs().max(dy.abs()); set!(x, y, q != 2 && q != 4); } } } }
    if v > 1 { let c = v / 7 + 2; let step = if v == 32 { 26 } else { (v * 4 + c * 2 + 1) / (c * 2 - 2) * 2 }; let mut p: Vec<usize> = (0..c - 1).map(|i| n - 7 - i * step).collect(); p.push(6); p.reverse(); for i in 0..c { for j in 0..c { if !(i == 0 && j == 0 || i == 0 && j == c - 1 || i == c - 1 && j == 0) { for dy in -2i32..=2 { for dx in -2i32..=2 { set!(p[i] as i32 + dx, p[j] as i32 + dy, dx.abs().max(dy.abs()) != 1); } } } } } }
    if v >= 7 { let mut r = v; for _ in 0..12 { r = r << 1 ^ (r >> 11) * 0x1F25; } let b = v << 12 | r; for i in 0..18 { let c = b >> i & 1 == 1; let (x, y) = (n - 11 + i % 3, i / 3); set!(x, y, c); set!(y, x, c); } }
    let format = |m: &mut Vec<bool>, fixed: &mut Vec<bool>, mask: usize| { let d = (if l == 0 { 1 } else { 0 }) << 3 | mask; let mut r = d; for _ in 0..10 { r = r << 1 ^ (r >> 9) * 0x537; } let b = (d << 10 | r) ^ 0x5412; let q = |i: usize| b >> i & 1 == 1; let mut s = |x: usize, y: usize, c: bool| { m[y * n + x] = c; fixed[y * n + x] = true; }; for i in 0..6 { s(8, i, q(i)); } s(8, 7, q(6)); s(8, 8, q(7)); s(7, 8, q(8)); for i in 9..15 { s(14 - i, 8, q(i)); } for i in 0..8 { s(n - 1 - i, 8, q(i)); } for i in 8..15 { s(8, n - 15 + i, q(i)); } s(8, n - 8, true); }; format(&mut m, &mut fixed, 0);
    // the data goes up and down in pairs of columns
    let (mut i, mut right) = (0, n as i32 - 1); while right >= 1 { if right == 6 { right = 5; } for vert in 0..n { for j in 0..2 { let x = (right - j) as usize; let up = (right + 1) & 2 == 0; let y = if up { n - 1 - vert } else { vert }; if !fixed[y * n + x] && i < all.len() * 8 { m[y * n + x] = all[i >> 3] >> (7 - (i & 7)) & 1 == 1; i += 1; } } } right -= 2; }
    let flip = |m: &mut Vec<bool>, k: usize| for y in 0..n { for x in 0..n { let c = match k { 0 => (x + y) % 2 == 0, 1 => y % 2 == 0, 2 => x % 3 == 0, 3 => (x + y) % 3 == 0, 4 => (x / 3 + y / 2) % 2 == 0, 5 => x * y % 2 + x * y % 3 == 0, 6 => (x * y % 2 + x * y % 3) % 2 == 0, _ => ((x + y) % 2 + x * y % 3) % 2 == 0 }; if c && !fixed[y * n + x] { m[y * n + x] ^= true; } } };
    let mut best = (usize::MAX, 0); for k in 0..8 { flip(&mut m, k); let mut f2 = vec![false; n * n]; format(&mut m, &mut f2, k); let s = ugly(&m, n); if s < best.0 { best = (s, k); } flip(&mut m, k); } flip(&mut m, best.1); let mut f2 = vec![false; n * n]; format(&mut m, &mut f2, best.1); Some(Qr { size: n, m })
}
/// how hard it is to read: the mask with the least is taken
fn ugly(m: &[bool], n: usize) -> usize {
    let mut s = 0; for dir in 0..2 { for a in 0..n { let g = |b: usize| if dir == 0 { m[a * n + b] } else { m[b * n + a] }; let (mut c, mut run) = (false, 0usize); let mut h = [0usize; 7]; let add = |r: usize, h: &mut [usize; 7]| { let r = if h[0] == 0 { r + n } else { r }; h.copy_within(0..6, 1); h[0] = r; }; let count = |h: &[usize; 7]| { let k = h[1]; let core = k > 0 && h[2] == k && h[3] == k * 3 && h[4] == k && h[5] == k; (core && h[0] >= k * 4 && h[6] >= k) as usize + (core && h[6] >= k * 4 && h[0] >= k) as usize };
        for b in 0..n { if g(b) == c { run += 1; if run == 5 { s += 3; } else if run > 5 { s += 1; } } else { add(run, &mut h); if !c { s += count(&h) * 40; } c = g(b); run = 1; } } if c { add(run, &mut h); run = 0; } run += n; add(run, &mut h); s += count(&h) * 40; } }
    for y in 0..n - 1 { for x in 0..n - 1 { let c = m[y * n + x]; if c == m[y * n + x + 1] && c == m[(y + 1) * n + x] && c == m[(y + 1) * n + x + 1] { s += 3; } } } let dark = m.iter().filter(|x| **x).count(); s + (((dark * 20).abs_diff(n * n * 10) + n * n - 1) / (n * n)).saturating_sub(1) * 10
}
