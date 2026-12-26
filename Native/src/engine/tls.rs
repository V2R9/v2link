//! Encrypted connections through Windows' own library (Schannel), for what is no web page: reading a server's certificate, and MQTT.
use crate::logic::parser::Res;
use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authentication::Identity::*;
use windows::Win32::Security::Credentials::SecHandle;
use windows::Win32::Security::Cryptography::*;

pub fn sha256(d: &[u8]) -> [u8; 32] { let mut o = [0u8; 32]; unsafe { let _ = BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, d, &mut o); } o }
pub fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
/// random bytes good enough for keys
pub fn random<const N: usize>() -> [u8; N] { let mut b = [0u8; N]; unsafe { let _ = BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG); } b }

pub struct Tls { s: TcpStream, cred: SecHandle, ctx: SecHandle, raw: Vec<u8>, plain: Vec<u8>, at: usize, head: usize, tail: usize, most: usize }
unsafe impl Send for Tls {}
fn buf(kind: u32, b: &mut [u8]) -> SecBuffer { SecBuffer { cbBuffer: b.len() as u32, BufferType: kind, pvBuffer: b.as_mut_ptr() as *mut c_void } }
fn none() -> SecBuffer { SecBuffer { cbBuffer: 0, BufferType: SECBUFFER_EMPTY, pvBuffer: std::ptr::null_mut() } }
fn desc(b: &mut [SecBuffer]) -> SecBufferDesc { SecBufferDesc { ulVersion: 0, cBuffers: b.len() as u32, pBuffers: b.as_mut_ptr() } }
fn bad(e: impl ToString) -> io::Error { io::Error::other(e.to_string()) }

impl Tls {
    /// name: the one in the certificate. check: refuse a certificate that Windows doesn’t trust. old: TLS 1.2 only (for a stream of messages)
    pub fn new(mut s: TcpStream, name: &str, check: bool, old: bool) -> io::Result<Tls> {
        unsafe {
            let mut p = TLS_PARAMETERS { grbitDisabledProtocols: if old { 0x2000 } else { 0 }, ..Default::default() }; let mut c = SCH_CREDENTIALS { dwVersion: SCH_CREDENTIALS_VERSION, dwFlags: (SCH_CRED_NO_DEFAULT_CREDS | SCH_USE_STRONG_CRYPTO | if check { SCHANNEL_CRED_FLAGS(0) } else { SCH_CRED_MANUAL_CRED_VALIDATION }).0, ..Default::default() }; if old { c.cTlsParameters = 1; c.pTlsParameters = &mut p; }
            let (mut cred, mut ctx) = (SecHandle::default(), SecHandle::default()); AcquireCredentialsHandleW(PCWSTR::null(), UNISP_NAME_W, SECPKG_CRED_OUTBOUND, None, Some(&c as *const _ as *const c_void), None, None, &mut cred, None).map_err(bad)?;
            let host: Vec<u16> = name.encode_utf16().chain([0]).collect(); let flags = ISC_REQ_SEQUENCE_DETECT | ISC_REQ_REPLAY_DETECT | ISC_REQ_CONFIDENTIALITY | ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_STREAM | if check { ISC_REQ_FLAGS(0) } else { ISC_REQ_MANUAL_CRED_VALIDATION }; let (mut raw, mut started, mut more): (Vec<u8>, bool, bool) = (vec![], false, false);
            loop {
                if started && (raw.is_empty() || more) { let mut b = [0u8; 16384]; let n = match s.read(&mut b) { Ok(0) => { let _ = FreeCredentialsHandle(&cred); return Err(bad("The connection was closed")); } Ok(n) => n, Err(e) => { let _ = FreeCredentialsHandle(&cred); return Err(e); } }; raw.extend_from_slice(&b[..n]); more = false; }
                let mut inb = [buf(SECBUFFER_TOKEN, &mut raw), none()]; let ind = desc(&mut inb); let mut outb = [SecBuffer { cbBuffer: 0, BufferType: SECBUFFER_TOKEN, pvBuffer: std::ptr::null_mut() }]; let mut outd = desc(&mut outb); let mut attr = 0u32; let mut next = SecHandle::default();
                let r = InitializeSecurityContextW(Some(&cred), if started { Some(&ctx) } else { None }, Some(host.as_ptr()), flags, 0, 0, if started { Some(&ind) } else { None }, 0, Some(if started { &mut ctx } else { &mut next }), Some(&mut outd), &mut attr, None); if !started { ctx = next; started = true; }
                if outb[0].cbBuffer > 0 && !outb[0].pvBuffer.is_null() { let w = s.write_all(std::slice::from_raw_parts(outb[0].pvBuffer as *const u8, outb[0].cbBuffer as usize)); let _ = FreeContextBuffer(outb[0].pvBuffer); w?; }
                if r == SEC_E_INCOMPLETE_MESSAGE { more = true; continue; } let extra = if inb[1].BufferType == SECBUFFER_EXTRA { inb[1].cbBuffer as usize } else { 0 }; if r == SEC_E_OK || r == SEC_I_CONTINUE_NEEDED { let n = raw.len(); raw.drain(..n - extra.min(n)); if r == SEC_E_OK { break; } } else { let _ = DeleteSecurityContext(&ctx); let _ = FreeCredentialsHandle(&cred); return Err(bad(format!("The secure connection failed ({:08x})", r.0))); }
            }
            let mut z = SecPkgContext_StreamSizes::default(); let _ = QueryContextAttributesW(&ctx, SECPKG_ATTR_STREAM_SIZES, &mut z as *mut _ as *mut c_void); Ok(Tls { s, cred, ctx, raw, plain: vec![], at: 0, head: z.cbHeader as usize, tail: z.cbTrailer as usize, most: z.cbMaximumMessage as usize })
        }
    }
    /// the certificate that the server showed
    pub fn cert(&self) -> Option<Vec<u8>> { unsafe { let mut p: *const CERT_CONTEXT = std::ptr::null(); QueryContextAttributesW(&self.ctx, SECPKG_ATTR_REMOTE_CERT_CONTEXT, &mut p as *mut _ as *mut c_void).ok()?; if p.is_null() { return None; } let v = std::slice::from_raw_parts((*p).pbCertEncoded, (*p).cbCertEncoded as usize).to_vec(); let _ = CertFreeCertificateContext(Some(p)); Some(v) } }
    pub fn socket(&self) -> &TcpStream { &self.s }
    /// something can be read without waiting for the network
    pub fn ready(&self) -> bool { self.at < self.plain.len() || self.raw.len() >= 5 && self.raw.len() >= 5 + ((self.raw[3] as usize) << 8 | self.raw[4] as usize) }
}
impl Read for Tls {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.at < self.plain.len() { let n = out.len().min(self.plain.len() - self.at); out[..n].copy_from_slice(&self.plain[self.at..self.at + n]); self.at += n; return Ok(n); }
            if !self.raw.is_empty() { unsafe {
                let mut b = [buf(SECBUFFER_DATA, &mut self.raw), none(), none(), none()]; let d = desc(&mut b); let r = DecryptMessage(&self.ctx, &d, 0, None);
                if r == SEC_E_OK { self.plain.clear(); self.at = 0; let mut extra = 0; for x in &b { if x.BufferType == SECBUFFER_DATA && x.cbBuffer > 0 { self.plain.extend_from_slice(std::slice::from_raw_parts(x.pvBuffer as *const u8, x.cbBuffer as usize)); } if x.BufferType == SECBUFFER_EXTRA { extra = x.cbBuffer as usize; } } let n = self.raw.len(); self.raw.drain(..n - extra); if !self.plain.is_empty() { continue; } if !self.raw.is_empty() { continue; } }
                else if r == SEC_I_CONTEXT_EXPIRED { return Ok(0); } else if r != SEC_E_INCOMPLETE_MESSAGE { return Err(bad(format!("The secure connection broke ({:08x})", r.0))); }
            } }
            let mut b = [0u8; 16384]; let n = self.s.read(&mut b)?; if n == 0 { return Ok(0); } self.raw.extend_from_slice(&b[..n]);
        }
    }
}
impl Write for Tls {
    fn write(&mut self, d: &[u8]) -> io::Result<usize> {
        let n = d.len().min(self.most.max(1)); let mut m = vec![0u8; self.head + n + self.tail]; m[self.head..self.head + n].copy_from_slice(&d[..n]); let (h, rest) = m.split_at_mut(self.head); let (b, t) = rest.split_at_mut(n); let mut v = [buf(SECBUFFER_STREAM_HEADER, h), buf(SECBUFFER_DATA, b), buf(SECBUFFER_STREAM_TRAILER, t), none()]; let q = desc(&mut v); let r = unsafe { EncryptMessage(&self.ctx, 0, &q, 0) }; if r != SEC_E_OK { return Err(bad(format!("The secure connection broke ({:08x})", r.0))); }
        let len = (v[0].cbBuffer + v[1].cbBuffer + v[2].cbBuffer) as usize; self.s.write_all(&m[..len])?; Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { self.s.flush() }
}
impl Drop for Tls { fn drop(&mut self) { unsafe { let _ = DeleteSecurityContext(&self.ctx); let _ = FreeCredentialsHandle(&self.cred); } } }

pub fn dial(host: &str, port: u16, ms: u64) -> Res<TcpStream> { let l: Vec<_> = (host, port).to_socket_addrs().map_err(|_| "The address could not be found")?.collect(); let t = Duration::from_millis(ms); let mut e = "The server can’t be reached".to_string(); for a in l.iter().take(3) { match TcpStream::connect_timeout(a, t) { Ok(s) => { let _ = s.set_read_timeout(Some(t)); let _ = s.set_write_timeout(Some(t)); let _ = s.set_nodelay(true); return Ok(s); } Err(x) => if x.kind() == io::ErrorKind::TimedOut { e = "The server did not answer".into(); } } } Err(e) }
/// the fingerprint of the certificate a server shows right now
pub fn cert_hash(host: &str, port: u16, name: &str) -> Res<String> { let s = dial(host, port, 6000)?; let t = Tls::new(s, if name.is_empty() { host } else { name }, false, false).map_err(|e| e.to_string())?; t.cert().map(|c| hex(&sha256(&c))).ok_or("The server showed no certificate".into()) }
