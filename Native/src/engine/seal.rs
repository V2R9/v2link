//! The encryption between friends: Windows' own AES, key exchange and hashing. The same on the wire as V2Link 1.x.
use super::sys::wide;
use super::tls::{hex, random, sha256};
use crate::logic::parser::Res;
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL, NTSTATUS};
use windows::Win32::Security::Cryptography::*;

// with plain pointers: these work inside one buffer
windows::core::link!("bcrypt.dll" "system" fn BCryptEncrypt(key: BCRYPT_KEY_HANDLE, src: *const u8, n: u32, info: *const c_void, iv: *mut u8, niv: u32, dst: *mut u8, m: u32, done: *mut u32, flags: u32) -> NTSTATUS);
windows::core::link!("bcrypt.dll" "system" fn BCryptDecrypt(key: BCRYPT_KEY_HANDLE, src: *const u8, n: u32, info: *const c_void, iv: *mut u8, niv: u32, dst: *mut u8, m: u32, done: *mut u32, flags: u32) -> NTSTATUS);
windows::core::link!("kernel32.dll" "system" fn LCMapStringEx(locale: PCWSTR, flags: u32, src: *const u16, n: i32, dst: *mut u16, m: i32, ver: *const c_void, res: *const c_void, sort: isize) -> i32);
fn ok(s: NTSTATUS) -> Res<()> { if s.0 == 0 { Ok(()) } else { Err(format!("Windows encryption error 0x{:08X}", s.0)) } }

/// AES-256-GCM
pub struct Aead(BCRYPT_KEY_HANDLE);
unsafe impl Send for Aead {}
unsafe impl Sync for Aead {}
impl Drop for Aead { fn drop(&mut self) { unsafe { let _ = BCryptDestroyKey(self.0); } } }
const TAG: usize = 16;
impl Aead {
    pub fn new(key: &[u8]) -> Res<Aead> { let mut k = BCRYPT_KEY_HANDLE::default(); ok(unsafe { BCryptGenerateSymmetricKey(BCRYPT_AES_GCM_ALG_HANDLE, &mut k, None, key, 0) })?; Ok(Aead(k)) }
    fn info(nonce: &[u8; 12], tag: *mut u8) -> BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO { BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO { cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32, dwInfoVersion: 1, pbNonce: nonce.as_ptr() as *mut u8, cbNonce: 12, pbTag: tag, cbTag: TAG as u32, ..Default::default() } }
    /// b[at..] becomes unreadable, and 16 bytes longer. A key must never see the same nonce twice.
    fn seal(&self, nonce: &[u8; 12], b: &mut Vec<u8>, at: usize) -> bool { let n = b.len() - at; b.resize(b.len() + TAG, 0); let p = unsafe { b.as_mut_ptr().add(at) }; let i = Aead::info(nonce, unsafe { p.add(n) }); let mut done = 0; unsafe { BCryptEncrypt(self.0, p, n as u32, &i as *const _ as *const c_void, std::ptr::null_mut(), 0, p, n as u32, &mut done, 0) }.0 == 0 }
    /// readable again, in place; None: damaged, or made with another key
    fn open<'a>(&self, nonce: &[u8; 12], b: &'a mut [u8]) -> Option<&'a mut [u8]> { let n = b.len().checked_sub(TAG)?; let p = b.as_mut_ptr(); let i = Aead::info(nonce, unsafe { p.add(n) }); let mut done = 0; if unsafe { BCryptDecrypt(self.0, p, n as u32, &i as *const _ as *const c_void, std::ptr::null_mut(), 0, p, n as u32, &mut done, 0) }.0 != 0 { return None; } Some(&mut b[..n]) }
    /// a single message: a random nonce goes in front
    pub fn note(&self, d: &[u8]) -> Vec<u8> { let n = random::<12>(); let mut b = n.to_vec(); b.extend_from_slice(d); self.seal(&n, &mut b, 12); b }
    pub fn read(&self, d: &[u8]) -> Option<Vec<u8>> { if d.len() < 12 + TAG { return None; } let n: [u8; 12] = d[..12].try_into().unwrap(); let mut b = d[12..].to_vec(); self.open(&n, &mut b).map(|x| x.to_vec()) }
}

pub fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] { let mut o = [0u8; 32]; unsafe { let _ = BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key), &parts.concat(), &mut o); } o }
/// one labelled key out of a strong secret
pub fn key(secret: &[u8], label: &str) -> [u8; 32] { hmac(secret, &[label.as_bytes(), &[1]]) }
/// name and password of a network → the secret every member shares. Slow on purpose, against guessing.
pub fn password(name: &str, pass: &str) -> Res<[u8; 32]> { let salt = format!("v2link-net-1|{}", lower(name.trim())); let mut o = [0u8; 32]; ok(unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(pass.as_bytes()), Some(salt.as_bytes()), 600_000, &mut o, 0) })?; Ok(o) }
/// small letters the way Windows makes them (all members have to agree on it)
fn lower(s: &str) -> String { let w: Vec<u16> = s.encode_utf16().collect(); if w.is_empty() { return String::new(); } let mut o = vec![0u16; w.len() * 2]; let e = wide(""); let n = unsafe { LCMapStringEx(PCWSTR(e.as_ptr()), 0x100, w.as_ptr(), w.len() as i32, o.as_mut_ptr(), o.len() as i32, std::ptr::null(), std::ptr::null(), 0) }; if n > 0 { String::from_utf16_lossy(&o[..n as usize]) } else { s.to_lowercase() } }

/// a key pair (P-256). The public half travels as 64 bytes.
pub struct Pair { key: BCRYPT_KEY_HANDLE, pub public: [u8; 64] }
unsafe impl Send for Pair {}
impl Drop for Pair { fn drop(&mut self) { unsafe { let _ = BCryptDestroyKey(self.key); } } }
impl Pair {
    fn of(key: BCRYPT_KEY_HANDLE) -> Res<Pair> { let mut p = Pair { key, public: [0; 64] }; let b = p.blob(BCRYPT_ECCPUBLIC_BLOB)?; p.public.copy_from_slice(b.get(8..72).ok_or("Windows encryption error")?); Ok(p) }
    fn blob(&self, kind: PCWSTR) -> Res<Vec<u8>> { let mut b = vec![0u8; 256]; let mut n = 0; ok(unsafe { BCryptExportKey(self.key, None, kind, Some(&mut b), &mut n, 0) })?; b.truncate(n as usize); Ok(b) }
    pub fn new() -> Res<Pair> { let mut k = BCRYPT_KEY_HANDLE::default(); unsafe { ok(BCryptGenerateKeyPair(BCRYPT_ECDH_P256_ALG_HANDLE, &mut k, 256, 0))?; ok(BCryptFinalizeKeyPair(k, 0))?; } Pair::of(k) }
    pub fn export(&self) -> Res<Vec<u8>> { self.blob(BCRYPT_ECCPRIVATE_BLOB) }
    pub fn import(b: &[u8]) -> Res<Pair> { let mut k = BCRYPT_KEY_HANDLE::default(); ok(unsafe { BCryptImportKeyPair(BCRYPT_ECDH_P256_ALG_HANDLE, None, BCRYPT_ECCPRIVATE_BLOB, &mut k, b, 0) })?; Pair::of(k) }
    /// the secret that this pair and the other public key have in common
    pub fn agree(&self, other: &[u8]) -> Res<[u8; 32]> {
        let mut b = 0x314B_4345u32.to_le_bytes().to_vec(); b.extend(32u32.to_le_bytes()); b.extend_from_slice(other); let mut o = [0u8; 32];
        unsafe {
            let mut k = BCRYPT_KEY_HANDLE::default(); ok(BCryptImportKeyPair(BCRYPT_ECDH_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut k, &b, 0))?; // refuses a point that is not on the curve
            let mut s = BCRYPT_SECRET_HANDLE::default(); let r = ok(BCryptSecretAgreement(self.key, k, &mut s, 0)); let _ = BCryptDestroyKey(k); r?;
            let mut alg = wide("SHA256"); let mut p = [BCryptBuffer { cbBuffer: alg.len() as u32 * 2, BufferType: KDF_HASH_ALGORITHM, pvBuffer: alg.as_mut_ptr() as *mut c_void }]; let d = BCryptBufferDesc { ulVersion: 0, cBuffers: 1, pBuffers: p.as_mut_ptr() }; let mut n = 0; let r = ok(BCryptDeriveKey(s, BCRYPT_KDF_HASH, Some(&d), Some(&mut o), &mut n, 0)); let _ = BCryptDestroySecret(s); r?;
        }
        Ok(o)
    }
}
/// who somebody is: a short fingerprint of their permanent public key
pub fn id_of(public: &[u8]) -> String { hex(&sha256(public)[..8]) }

/// locked to this Windows account
pub fn protect(d: &[u8]) -> Option<Vec<u8>> { let i = CRYPT_INTEGER_BLOB { cbData: d.len() as u32, pbData: d.as_ptr() as *mut u8 }; let mut o = CRYPT_INTEGER_BLOB::default(); unsafe { CryptProtectData(&i, PCWSTR::null(), None, None, None, 1, &mut o).ok()?; } Some(taken(o)) }
pub fn unprotect(d: &[u8]) -> Option<Vec<u8>> { let i = CRYPT_INTEGER_BLOB { cbData: d.len() as u32, pbData: d.as_ptr() as *mut u8 }; let mut o = CRYPT_INTEGER_BLOB::default(); unsafe { CryptUnprotectData(&i, None, None, None, None, 1, &mut o).ok()?; } Some(taken(o)) }
fn taken(o: CRYPT_INTEGER_BLOB) -> Vec<u8> { unsafe { let v = std::slice::from_raw_parts(o.pbData, o.cbData as usize).to_vec(); let _ = LocalFree(Some(HLOCAL(o.pbData as *mut c_void))); v } }

pub const HEAD: usize = 12;
pub const OVER: usize = HEAD + TAG;
/// The keys between two members of one network. Both sides work out the same ones from the network's password, both permanent keys and both
/// one-time keys: neither the meeting server, nor a friend who passes packets on, nor another member can read them.
pub struct Session { pub rx_index: u32, tx_index: u32, tx_mask: u64, rx_mask: u64, tx: Aead, rx: Aead, count: u64, top: u64, seen: [u64; 32] }
impl Session {
    pub fn new(psk: &[u8], me: &str, peer: &str, mine: &Pair, my_once: &Pair, theirs: &[u8], their_once: &[u8]) -> Res<Session> {
        let low = me < peer; let (lo, hi) = if low { (&my_once.public[..], their_once) } else { (their_once, &my_once.public[..]) }; let secret = hmac(psk, &[&my_once.agree(their_once)?, &mine.agree(theirs)?, lo, hi]); let (up, down) = if low { ("low>high", "high>low") } else { ("high>low", "low>high") };
        let (a, b) = (key(&secret, &format!("{up}|head")), key(&secret, &format!("{down}|head"))); let n4 = |k: &[u8; 32]| u32::from_le_bytes(k[..4].try_into().unwrap()); let n8 = |k: &[u8; 32]| u64::from_le_bytes(k[8..16].try_into().unwrap());
        Ok(Session { tx: Aead::new(&key(&secret, up))?, rx: Aead::new(&key(&secret, down))?, tx_index: n4(&a), tx_mask: n8(&a), rx_index: n4(&b), rx_mask: n8(&b), count: 0, top: 0, seen: [0; 32] })
    }
    /// kind and body → a packet, after `room` free bytes
    pub fn seal(&mut self, kind: u8, body: &[&[u8]], room: usize) -> Vec<u8> {
        self.count += 1; let c = self.count; let mut nonce = [0u8; 12]; nonce[4..].copy_from_slice(&c.to_le_bytes()); let mut b = Vec::with_capacity(room + HEAD + 1 + body.iter().map(|x| x.len()).sum::<usize>() + TAG);
        b.resize(room, 0); b.extend(self.tx_index.to_le_bytes()); b.extend((c ^ self.tx_mask).to_le_bytes()); b.push(kind); for x in body { b.extend_from_slice(x); } self.tx.seal(&nonce, &mut b, room + HEAD); b
    }
    /// None: not genuine, or seen before
    pub fn open<'a>(&mut self, p: &'a mut [u8]) -> Option<&'a mut [u8]> {
        if p.len() < OVER { return None; } let c = u64::from_le_bytes(p[4..12].try_into().unwrap()) ^ self.rx_mask; if self.old(c) { return None; } let mut nonce = [0u8; 12]; nonce[4..].copy_from_slice(&c.to_le_bytes()); let d = self.rx.open(&nonce, &mut p[HEAD..])?;
        if c > self.top { let (a, b) = (self.top / 64, c / 64); let mut i = a + 1; while i <= b && i <= a + 32 { self.seen[(i % 32) as usize] = 0; i += 1; } self.top = c; } self.seen[(c / 64 % 32) as usize] |= 1 << (c % 64); Some(d)
    }
    /// up to 2000 packets may come out of order
    fn old(&self, c: u64) -> bool { c == 0 || c.saturating_add(1984) <= self.top || c <= self.top && self.seen[(c / 64 % 32) as usize] & 1 << (c % 64) != 0 }
}
#[cfg(test)] mod t { use super::*;
    #[test] fn talk() {
        let (a, b, ao, bo) = (Pair::new().unwrap(), Pair::new().unwrap(), Pair::new().unwrap(), Pair::new().unwrap()); let a2 = Pair::import(&a.export().unwrap()).unwrap(); assert_eq!(a.public, a2.public); let (ia, ib) = (id_of(&a.public), id_of(&b.public)); let psk = [7u8; 32];
        let mut x = Session::new(&psk, &ia, &ib, &a2, &ao, &b.public, &bo.public).unwrap(); let mut y = Session::new(&psk, &ib, &ia, &b, &bo, &a.public, &ao.public).unwrap(); assert_eq!(x.tx_index, y.rx_index); let mut l: Vec<Vec<u8>> = (0..3000u32).map(|i| x.seal(3, &[&i.to_le_bytes(), b"hello"], 0)).collect();
        assert_eq!(y.open(&mut l[1].clone()).unwrap()[1..5], [1, 0, 0, 0]); assert!(y.open(&mut l[1].clone()).is_none()); assert!(y.open(&mut l[0].clone()).is_some()); assert!(y.open(&mut l[2999]).is_some()); assert!(y.open(&mut l[900]).is_none()); assert!(y.open(&mut l[1200]).is_some()); l[1300][20] ^= 1; assert!(y.open(&mut l[1300]).is_none());
        let n = Aead::new(&key(&password("Friday Games ", "pass-word-1").unwrap(), "notes")).unwrap(); assert_eq!(n.read(&n.note(b"abc")).unwrap(), b"abc"); assert_eq!(unprotect(&protect(b"secret").unwrap()).unwrap(), b"secret");
    }
}
