//! Compares this code with the answers of the app before it (V2LINK_CASES: a file made by that app's own code).
use super::{common::*, config::*, json::*, parser, text};
use std::collections::HashMap;
/// numbers in links and texts are compared by what they say
fn same(a: &Value, b: &Value, at: String, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => { for (k, v) in x { match y.get(k) { Some(w) => same(v, w, format!("{at}.{k}"), out), None => out.push(format!("{at}.{k}: missing, was {}", short(v))) } } for (k, v) in y { if !x.contains_key(k) { out.push(format!("{at}.{k}: extra {}", short(v))); } } }
        (Value::Array(x), Value::Array(y)) => { if x.len() != y.len() { out.push(format!("{at}: {} instead of {} entries", y.len(), x.len())); } for (i, (v, w)) in x.iter().zip(y).enumerate() { same(v, w, format!("{at}.{i}"), out); } }
        (Value::Number(x), Value::Number(y)) if x.as_f64() == y.as_f64() => {} _ => if a != b { out.push(format!("{at}: {} instead of {}", short(b), short(a))); }
    }
}
fn short(v: &Value) -> String { v.to_string().chars().take(140).collect() }
struct Tally(HashMap<&'static str, (usize, usize)>);
impl Tally { fn one(&mut self, k: &'static str, want: &Value, got: &Value, about: &str) { let mut d = vec![]; same(want, got, String::new(), &mut d); let t = self.0.entry(k).or_default(); t.0 += 1; if !d.is_empty() { t.1 += 1; if t.1 <= 4 { println!("{k}: {about}\n   {}", d.into_iter().take(5).collect::<Vec<_>>().join("\n   ")); } } } }
fn opts(o: &Value) -> Opts {
    let map = |k: &str| o.at(k).as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), say(v))).collect()).unwrap_or_default(); let l = o.at("links");
    Opts { host_ips: map("hostIps"), pins: map("pins"), udp_pool: o.a("udpPool").to_vec(), lan_socks: o.i("lanSocks"), loop_name: o.s("loop").into(), dns_vpn: o.s("dnsVpn").into(), links: l.is_object().then(|| Dialer { port: l.i("port"), pass: l.s("pass").into(), both: l.b("both"), loop_name: l.s("loop").into(), card: l.s("card").into() }) }
}
#[test]
fn like_before() {
    let Ok(f) = std::env::var("V2LINK_CASES") else { return }; let c: Value = serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap(); let mut t = Tally(HashMap::new()); let ans = |r: Result<Value, String>| r.unwrap_or_else(|e| { let _ = e; json!({ "error": 1 }) }); // (the app before switched Mux on for HTTP/2 servers although they run over XHTTP now, where it does not belong)
    let want = |v: &Value| if v.b("error") { json!({ "error": 1 }) } else { let mut v = v.clone(); for o in v.list("outbounds") { if o.s("streamSettings.network") == "xhttp" { o.del("mux"); } } v };
    for x in c.a("parse") { let (p, e) = parser::parse_input(x.s("t")); let l: Vec<String> = p.iter().map(parser::to_link).collect(); let mut w = x.clone(); w.del("t"); for q in w.list("profiles") { q.del("id"); } t.one("links", &w, &json!({ "profiles": p, "errors": e.len(), "links": l }), &x.s("t").chars().take(60).collect::<String>()); }
    for x in c.a("fields") { let f = parser::fields(x.at("ob")); let back = parser::from_fields(&f, x.at("ob")); t.one("fields", x.at("f"), &f, x.s("ob.protocol")); t.one("fields back", x.at("back"), &back, x.s("ob.protocol")); }
    let full = |x: &Value| { let mut s = x.at("st").clone(); s.put("profiles", c.at("good").clone()); s };
    for (i, x) in c.a("config").iter().enumerate() { t.one("config", &want(x.at("cfg")), &ans(build(&full(x), x.at("p"), &opts(x.at("o")))), &format!("#{i} {} {} auto {}", x.s("p.protocol"), x.s("st.settings.mode"), x.b("p.auto"))); }
    for (i, x) in c.a("plan").iter().enumerate() {
        let n: HashMap<String, String> = x.at("nm").as_object().unwrap().iter().map(|(k, v)| (k.clone(), say(v))).collect(); let p = live_plan(x.at("a"), x.at("b"), &n, 7, &strings(x.a("force")));
        let got = p.map(|p| json!({ "add": p.add, "remove": p.remove, "routing": p.routing, "names": p.names, "same": p.same })).unwrap_or(Value::Null); t.one("plan", x.at("plan"), &got, &format!("#{i}"));
    }
    for x in c.a("bench") { let (cfg, ports) = build_bench(&full(x), x.a("l"), 20000, &opts(x.at("o"))); let mut w = x.at("r").clone(); let mut g = json!({ "ports": ports, "config": cfg }); for v in [&mut w, &mut g] { for p in v.list("ports") { if p.has("error") { p.put("error", 1); } } } t.one("bench", &w, &g, ""); }
    for x in c.a("tune") { let r = build_tune(&full(x), x.at("p"), x.a("sets"), 21000, &opts(x.at("o"))); let w = if x.b("r.error") { json!({ "error": 1 }) } else { want(x.at("r.config")) }; t.one("tune", &w, &ans(r), x.s("p.protocol")); }
    for x in c.a("hosts") { t.one("hosts", x.at("h"), &json!(server_hosts(&full(x), x.at("p"))), ""); }
    for x in c.a("settings") { let mut s = normalize_settings(x.at("raw")); for r in s.list("rules") { if r.s("id") != "q" { r.del("id"); } } t.one("settings", x.at("s"), &s, &x.at("raw").to_string()); }
    for x in c.a("small") { let g: Value = match x.s("k") { "domain" => clean_domain(x.s("a")).into(), "type" => detect_type(x.s("a")).into(), "in" => ip_in_rule(x.s("a"), x.s("v")).into(), "bytes" => text::bytes(x.f("n")).into(), _ => text::duration(x.i("n")).into() }; t.one("small", x.at("r"), &g, &x.to_string()); }
    let mut all: Vec<_> = t.0.iter().collect(); all.sort(); let bad: usize = all.iter().map(|x| x.1 .1).sum(); println!("{}", all.iter().map(|(k, (n, b))| format!("{k} {}/{n}", n - b)).collect::<Vec<_>>().join(", ")); assert!(bad == 0, "{bad} differ");
}
