//! Loosely typed JSON, read the way the settings file is written: by path ("settings.vnext.0.users.0.flow"), with an empty
//! answer for whatever is missing. The settings file and every server are kept as they came, so nothing unknown gets lost.
pub use serde_json::{json, Map, Value};

static NULL: Value = Value::Null;

pub trait J {
    fn at(&self, path: &str) -> &Value;
    fn s(&self, path: &str) -> &str { self.at(path).as_str().unwrap_or("") }
    fn a(&self, path: &str) -> &[Value] { self.at(path).as_array().map(|x| x.as_slice()).unwrap_or(&[]) }
    fn b(&self, path: &str) -> bool { truthy(self.at(path)) }
    fn has(&self, path: &str) -> bool { !self.at(path).is_null() }
    /// a number, also when it was saved as text
    fn num(&self, path: &str) -> Option<f64> { number(self.at(path)) }
    fn i(&self, path: &str) -> i64 { self.num(path).unwrap_or(0.0) as i64 }
    fn f(&self, path: &str) -> f64 { self.num(path).unwrap_or(0.0) }
    fn text(&self, path: &str) -> String { say(self.at(path)) }
    fn put(&mut self, path: &str, v: impl Into<Value>);
    fn del(&mut self, path: &str) -> Value;
    /// the place itself, made if it is missing
    fn slot(&mut self, path: &str) -> &mut Value;
    fn list(&mut self, path: &str) -> &mut Vec<Value>;
}

pub fn truthy(v: &Value) -> bool {
    match v { Value::Null => false, Value::Bool(b) => *b, Value::Number(n) => n.as_f64().map_or(false, |x| x != 0.0), Value::String(s) => !s.is_empty(), _ => true }
}
pub fn number(v: &Value) -> Option<f64> {
    match v { Value::Number(n) => n.as_f64(), Value::String(s) => s.trim().parse().ok(), Value::Bool(b) => Some(*b as i32 as f64), _ => None }
}
pub fn say(v: &Value) -> String {
    match v { Value::Null => String::new(), Value::String(s) => s.clone(), other => other.to_string() }
}
/// digits at the beginning, like a link writes a port
pub fn int(s: &str) -> Option<i64> {
    let s = s.trim_start(); let (neg, d) = match s.strip_prefix('-') { Some(r) => (true, r), None => (false, s.strip_prefix('+').unwrap_or(s)) };
    let n = d.bytes().take_while(u8::is_ascii_digit).count(); d[..n].parse::<i64>().ok().map(|x| if neg { -x } else { x })
}
pub fn opt(n: Option<i64>) -> Value { n.map(Value::from).unwrap_or(Value::Null) }

impl J for Value {
    fn at(&self, path: &str) -> &Value {
        let mut v = self;
        for k in path.split('.') {
            v = match v { Value::Object(m) => m.get(k).unwrap_or(&NULL), Value::Array(a) => k.parse::<usize>().ok().and_then(|i| a.get(i)).unwrap_or(&NULL), _ => return &NULL };
        }
        v
    }
    fn slot(&mut self, path: &str) -> &mut Value {
        let mut v = self;
        for k in path.split('.') {
            if let Ok(i) = k.parse::<usize>() { if let Value::Array(a) = v { while a.len() <= i { a.push(Value::Null); } v = &mut a[i]; continue; } unreachable!("not a list: {path}"); }
            if !v.is_object() { *v = Value::Object(Map::new()); }
            v = v.as_object_mut().unwrap().entry(k).or_insert(Value::Null);
        }
        v
    }
    fn put(&mut self, path: &str, v: impl Into<Value>) { *self.slot(path) = v.into(); }
    fn del(&mut self, path: &str) -> Value {
        let (at, k) = match path.rsplit_once('.') { Some((a, k)) => { if !self.has(a) { return Value::Null; } (self.slot(a), k) } None => (self, path) };
        at.as_object_mut().and_then(|m| m.shift_remove(k)).unwrap_or(Value::Null)
    }
    fn list(&mut self, path: &str) -> &mut Vec<Value> { let v = self.slot(path); if !v.is_array() { *v = Value::Array(vec![]); } v.as_array_mut().unwrap() }
}

/// without what is empty
pub fn clean(mut v: Value) -> Value {
    if let Value::Object(m) = &mut v { m.retain(|_, x| match x { Value::Null => false, Value::String(s) => !s.is_empty(), Value::Array(a) => !a.is_empty(), _ => true }); }
    v
}
/// the first that says something
pub fn first(list: &[&str]) -> String { list.iter().find(|s| !s.is_empty()).unwrap_or(&"").to_string() }
pub fn merge(into: &mut Value, more: Value) { if let (Value::Object(a), Value::Object(b)) = (into, more) { for (k, v) in b { a.insert(k, v); } } }
pub fn strings(v: &[Value]) -> Vec<String> { v.iter().filter_map(|x| x.as_str().map(String::from)).collect() }
