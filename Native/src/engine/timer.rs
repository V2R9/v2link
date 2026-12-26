//! Things that have to happen later. One sleeping thread for all of them; each runs on a thread of its own.
use super::sys::go;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
struct T { due: Instant, key: String, f: Box<dyn FnOnce() + Send> }
static Q: Mutex<Vec<T>> = Mutex::new(Vec::new());
static C: Condvar = Condvar::new();
/// the same key again puts the earlier one off ("" = no key)
pub fn later(key: &str, ms: u64, f: impl FnOnce() + Send + 'static) { put(key, ms, Box::new(f)) }
fn put(key: &str, ms: u64, f: Box<dyn FnOnce() + Send>) {
    static S: OnceLock<()> = OnceLock::new(); S.get_or_init(|| go(work)); let mut q = Q.lock().unwrap(); if !key.is_empty() { q.retain(|t| t.key != key); } q.push(T { due: Instant::now() + Duration::from_millis(ms), key: key.into(), f }); C.notify_one();
}
pub fn cancel(key: &str) { Q.lock().unwrap().retain(|t| t.key != key); }
/// again and again; f says after how many ms the next time is (0 = no more). The next one only starts when this one is done.
pub fn every(key: &'static str, first: u64, f: impl Fn() -> u64 + Send + Sync + 'static) { let f: std::sync::Arc<dyn Fn() -> u64 + Send + Sync> = std::sync::Arc::new(f); fn next(key: &'static str, ms: u64, f: std::sync::Arc<dyn Fn() -> u64 + Send + Sync>) { later(key, ms, move || { let n = f(); if n > 0 { next(key, n, f); } }); } next(key, first, f); }
fn work() {
    let mut q = Q.lock().unwrap();
    loop {
        let now = Instant::now(); let mut i = 0; while i < q.len() { if q[i].due <= now { let t = q.swap_remove(i); go(t.f); } else { i += 1; } }
        q = match q.iter().map(|t| t.due).min() { Some(d) => C.wait_timeout(q, d.saturating_duration_since(now)).unwrap().0, None => C.wait(q).unwrap() };
    }
}
