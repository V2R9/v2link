//! Small questions to servers.
use super::sys::{go, nap};
use super::tls::dial;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;
/// how long a TCP connection takes, for many servers side by side; -1 = no answer
pub fn tcping(list: Vec<(String, String, u16)>, ms: u64, one: impl Fn(&str, i64) + Send + Sync + 'static) -> HashMap<String, i64> {
    let q = Arc::new(Mutex::new(list)); let out: Arc<Mutex<HashMap<String, i64>>> = Arc::default(); let one = Arc::new(one); let n = q.lock().unwrap().len(); let mut t = vec![];
    for _ in 0..n.min(16) { let (q, out, one) = (q.clone(), out.clone(), one.clone()); let (s, r) = std::sync::mpsc::channel::<()>(); go(move || { let _s = s; loop { let Some((id, h, p)) = q.lock().unwrap().pop() else { return }; let w = Instant::now(); let v = if dial(&h, p, ms).is_ok() { w.elapsed().as_millis() as i64 } else { -1 }; one(&id, v); out.lock().unwrap().insert(id, v); } }); t.push(r); }
    for r in t { while r.recv().is_ok() { nap(1); } } let m = out.lock().unwrap().clone(); m
}
