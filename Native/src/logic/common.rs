//! Settings, rules, public DNS servers, addresses: what every page shares.
use super::json::*;
use std::sync::atomic::{AtomicU64, Ordering};

pub const SITE_URL: &str = "https://v2r9.github.io/v2link/";
const DEFAULTS: &str = r#"{
    "mode": "proxy", "hotkey": true, "browserHost": true, "autoCheckUpdate": true, "autoPool": "all", "autoBy": "ping", "autoEvery": 5, "failover": true, "udpServer": "", "socksPort": 10808, "httpPort": 10809, "metricsPort": 10813, "allowLan": false,
    "routing": "all", "country": "", "rules": [], "adblock": true, "blockQuic": false, "autoConnect": false, "autoUpdate": true, "closeToTray": true, "minimizeToTray": true, "theme": "system", "fragment": false, "fragPackets": "tlshello", "fragLength": "100-200", "fragInterval": "10-20",
    "mux": true, "muxConcurrency": 8, "keepWarm": true, "allowPlainVless": false, "speedV2": 1, "logLevel": "warning", "accessLog": true, "tunMtu": 1500, "tunDns": "1.1.1.1, 8.8.8.8", "tunIpv6": true, "tunLeak": true, "tunQuic": false, "monitorEvery": 2,
    "dnsRemote": "cloudflare", "dnsDirect": "system", "dnsViaVpn": true, "dnsEncrypted": true, "dnsIpv6": false, "dnsHosts": "", "dnsCustom": [], "probePort": 10816
    }"#;
pub fn default_settings() -> Value { serde_json::from_str(DEFAULTS).unwrap() }
pub fn default_firewall() -> Value { json!({ "ips": [], "apps": [], "ports": [], "killSwitch": false, "ksLan": true, "ksDns": true, "ksApps": [] }) }

fn dns(id: &str, name: &str, group: &str, v4: &str, doh: bool, note: &str) -> Value {
    let v4: Vec<&str> = v4.split(' ').collect(); let mut d = json!({ "id": id, "name": name, "group": group, "v4": v4 }); if doh { d.put("doh", format!("https://{}/dns-query", v4[0])); } if !note.is_empty() { d.put("note", note); } d
}
/// Public servers that work everywhere. Those of one country are separate lists that people add with Import on the DNS page.
pub fn dns_presets() -> Vec<Value> {
    vec![
        dns("cloudflare", "Cloudflare", "global", "1.1.1.1 1.0.0.1", true, "Fast and private"), dns("google", "Google", "global", "8.8.8.8 8.8.4.4", true, "Reliable"), dns("quad9", "Quad9", "global", "9.9.9.9 149.112.112.112", true, "Blocks malware sites"),
        dns("adguard", "AdGuard", "global", "94.140.14.14 94.140.15.15", true, "Blocks ads and trackers"), dns("cf-family", "Cloudflare Family", "global", "1.1.1.3 1.0.0.3", true, "Blocks malware and adult sites"), dns("opendns", "OpenDNS", "global", "208.67.222.222 208.67.220.220", true, "Cisco"),
        dns("dnssb", "DNS.SB", "global", "185.222.222.222 45.11.45.11", true, "No logs"), dns("comodo", "Comodo", "global", "8.26.56.26 8.20.247.20", false, "Blocks malware sites"),
    ]
}
/// built in once: kept as the user's own servers if a setting still points at one
fn legacy_dns(id: &str) -> Option<Value> {
    Some(match id {
        "alidns" => dns(id, "AliDNS", "cn", "223.5.5.5 223.6.6.6", true, "Alibaba"), "dnspod" => dns(id, "DNSPod", "cn", "119.29.29.29 182.254.116.116", false, "Tencent"), "114dns" => dns(id, "114DNS", "cn", "114.114.114.114 114.114.115.115", false, ""),
        "yandex" => dns(id, "Yandex", "ru", "77.88.8.8 77.88.8.1", false, ""), "yandex-safe" => dns(id, "Yandex Safe", "ru", "77.88.8.88 77.88.8.2", false, "Blocks malware sites"), "shecan" => dns(id, "Shecan", "ir", "178.22.122.100 185.51.200.2", false, "Anti-sanction: opens sites that block Iran"),
        "electro" => dns(id, "Electro", "ir", "78.157.42.100 78.157.42.101", false, "Anti-sanction"), "403" => dns(id, "403.online", "ir", "10.202.10.202 10.202.10.102", false, "Anti-sanction"), "begzar" => dns(id, "Begzar", "ir", "185.55.226.26 185.55.225.25", false, "Anti-sanction"),
        "radar" => dns(id, "Radar Game", "ir", "10.202.10.10 10.202.10.11", false, "Gaming: lower ping, opens game servers"), "shatel" => dns(id, "Shatel", "ir", "85.15.1.14 85.15.1.15", false, "Internet provider DNS"), _ => return None,
    })
}
pub fn dns_list(s: &Value) -> Vec<Value> { let mut l = dns_presets(); l.extend(s.a("dnsCustom").iter().cloned()); l }
pub fn dns_find(s: &Value, id: &str) -> Option<Value> { dns_list(s).into_iter().find(|x| x.s("id") == id) }

pub fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) }
/// random enough for names, not for secrets
pub fn rnd() -> u64 { static S: AtomicU64 = AtomicU64::new(0); let mut x = S.load(Ordering::Relaxed); if x == 0 { x = now() as u64 ^ (std::process::id() as u64) << 40 ^ &S as *const _ as u64; } x = x.wrapping_add(0x9E37_79B9_7F4A_7C15); S.store(x, Ordering::Relaxed); let mut z = x; z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9); z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB); z ^ z >> 31 }
fn base36(mut n: u64) -> String { let mut v = vec![]; loop { v.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]); n /= 36; if n == 0 { break; } } v.reverse(); String::from_utf8(v).unwrap() }
pub fn uid() -> String { let r = base36(rnd()); let t = base36(now() as u64); format!("x{}{}", &r[..r.len().min(8)], &t[t.len().saturating_sub(4)..]) }

pub fn clean_domain(d: &str) -> String {
    let mut d = d.trim().to_lowercase(); if let Some(i) = d.find("://") { if i > 0 && d[..i].bytes().all(|c| c.is_ascii_lowercase()) { d = d[i + 3..].to_string(); } } let end = d.find(['/', ':', '?', '#']).unwrap_or(d.len()); d.truncate(end);
    let d = d.strip_prefix("*.").unwrap_or(&d); let d = d.strip_prefix("www.").unwrap_or(d); d.trim_matches('.').to_string()
}
pub fn is_domain(d: &str) -> bool { !d.is_empty() && d.len() <= 253 && d.split('.').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')) }
pub fn is_ip(s: &str) -> bool { let s = s.trim(); ip4(s).is_some() || s.contains(':') && s.bytes().all(|c| c.is_ascii_hexdigit() || c == b':') && s.split(':').count() <= 9 }
pub fn is_cidr(s: &str) -> bool { match s.trim().split_once('/') { None => is_ip(s), Some((ip, n)) => is_ip(ip) && n.parse::<u8>().map_or(false, |n| n <= if ip.contains(':') { 128 } else { 32 }) } }
pub fn is_range(s: &str) -> bool { s.split_once('-').map_or(false, |(a, b)| is_ip(a) && is_ip(b)) }
/// digits and dots, or something with a colon: no name to look up
pub fn ip_literal(h: &str) -> bool { h.contains(':') || !h.is_empty() && h.bytes().all(|c| c.is_ascii_digit() || c == b'.') }
pub fn ip4(s: &str) -> Option<u32> { let mut n = 0u32; let mut c = 0; for p in s.split('.') { if p.is_empty() || p.len() > 3 || !p.bytes().all(|b| b.is_ascii_digit()) { return None; } n = n << 8 | p.parse::<u8>().ok()? as u32; c += 1; if c > 4 { return None; } } (c == 4).then_some(n) }

/// what the user typed: domain, ip, app, geosite or geoip
pub fn detect_type(v: &str) -> &'static str {
    let v = v.trim().to_lowercase(); let b = v.as_bytes();
    if v.starts_with("geosite:") { "geosite" } else if v.starts_with("geoip:") { "geoip" } else if v.ends_with(".exe") || b.len() > 2 && b[0].is_ascii_alphabetic() && &b[1..3] == b":\\" { "app" } else if is_cidr(&v) || is_range(&v) { "ip" } else { "domain" }
}
pub fn normalize_rule(mut r: Value) -> Value {
    if !r.b("id") { r.put("id", uid()); } if !r.has("value") { let d = r.text("domain"); r.put("value", d); } if !r.b("type") { let t = if r.b("domain") { "domain" } else { detect_type(r.s("value")) }; r.put("type", t); }
    match r.s("type") { "domain" => { let d = clean_domain(r.s("value")); r.put("domain", d.clone()); r.put("value", d); } "geosite" | "geoip" => { let v = r.s("value").to_lowercase(); let v = v.trim_start_matches("geosite:").trim_start_matches("geoip:").to_string(); r.put("value", v); } _ => {} }
    if !["proxy", "direct", "block"].contains(&r.s("action")) { r.put("action", "proxy"); } if !r.has("enabled") { r.put("enabled", true); } r
}
pub fn is_cc(c: &str) -> bool { c.len() == 2 && c.bytes().all(|b| b.is_ascii_alphabetic()) }
/// fills in what is missing and brings older files up to date
pub fn normalize_settings(raw: &Value) -> Value {
    let mut s = default_settings(); if raw.is_object() { merge(&mut s, raw.clone()); }
    if raw.b("port") && !raw.b("socksPort") { s.put("socksPort", raw.num("port").map(|x| x as i64).filter(|x| *x > 0).unwrap_or(10808)); } if raw.is_object() && !raw.b("speedV2") { s.put("mux", true); s.put("keepWarm", true); s.put("speedV2", 1); }
    s.del("port"); if ["builtin", "external"].contains(&s.s("mode")) { s.put("mode", "proxy"); }
    let rules: Vec<Value> = s.a("rules").iter().cloned().map(normalize_rule).collect(); s.put("rules", rules); let own: Vec<Value> = s.a("dnsCustom").iter().filter(|x| x.b("id") && x.at("v4").is_array()).cloned().collect(); s.put("dnsCustom", own);
    for k in ["dnsRemote", "dnsDirect"] { if let Some(old) = legacy_dns(s.s(k)) { if !s.a("dnsCustom").iter().any(|x| x.s("id") == old.s("id")) { s.list("dnsCustom").push(old); } } }
    for (k, action) in [("directList", "direct"), ("proxyList", "proxy")] {
        let all = s.text(k); for d in all.split(|c: char| c == ',' || c.is_whitespace()).map(clean_domain).filter(|d| !d.is_empty()) { if !s.a("rules").iter().any(|r| r.s("type") == "domain" && r.s("value") == d) { s.list("rules").push(normalize_rule(json!({ "type": "domain", "value": d, "action": action }))); } }
    }
    if s.s("routing") == "bypass-ir" { s.put("routing", "bypass-country"); if !s.b("country") { s.put("country", "ir"); } } if s.s("routing") == "bypass-country" && !is_cc(s.s("country")) { s.put("routing", "all"); }
    for k in ["directList", "proxyList", "bypass", "webrtc", "adHide"] { s.del(k); } s
}
pub fn normalize_firewall(raw: &Value) -> Value { let mut f = default_firewall(); if raw.is_object() { merge(&mut f, raw.clone()); } for k in ["ips", "apps", "ports", "ksApps"] { f.list(k); } f }

pub fn domain_matches(host: &str, d: &str) -> bool { host == d || host.len() > d.len() && host.ends_with(d) && host.as_bytes()[host.len() - d.len() - 1] == b'.' }
fn expand6(a: &str) -> Vec<String> {
    let (h, t) = match a.split_once("::") { Some((h, t)) => (h, Some(t)), None => (a, None) }; let part = |s: &str| s.split(':').filter(|x| !x.is_empty()).map(|x| { let y = x.to_lowercase(); let z = y.trim_start_matches('0'); if z.is_empty() { "0".into() } else { z.to_string() } }).collect::<Vec<String>>();
    let mut v = part(h); if let Some(t) = t { let t = part(t); while v.len() + t.len() < 8 { v.push("0".into()); } v.extend(t); } v
}
pub fn ip_in_rule(ip: &str, v: &str) -> bool {
    let v = v.trim(); if v == ip { return true; }
    if let Some((a, b)) = v.split_once('-') { return matches!((ip4(a.trim()), ip4(b.trim()), ip4(ip)), (Some(a), Some(b), Some(x)) if x >= a && x <= b); }
    let Some((base, n)) = v.split_once('/') else { return false }; let n: u32 = n.parse().unwrap_or(0);
    if !v.contains(':') { return matches!((ip4(ip), ip4(base)), (Some(x), Some(b)) if n == 0 || (x ^ b) >> (32 - n.min(32)) == 0); }
    let g = (n / 16) as usize; ip.contains(':') && g > 0 && expand6(ip).iter().take(g).eq(expand6(base).iter().take(g))
}
/// what V2Link would do with a connection { n, path, ra, host, cc }: the rule that decides
pub fn rule_for<'a>(c: &Value, rules: &'a [Value]) -> Option<&'a Value> {
    let mut best: Option<&Value> = None; let (n, path, ra, host, cc) = (c.s("n").to_lowercase(), c.s("path").to_lowercase(), c.s("ra"), c.s("host"), c.s("cc"));
    for r in rules.iter().filter(|r| r.b("enabled")) {
        let v = r.s("value");
        match r.s("type") {
            "app" if !n.is_empty() && { let v = v.to_lowercase(); v == n || v == path } => return Some(r), "ip" if !ra.is_empty() && ip_in_rule(ra, v) => best = best.or(Some(r)),
            "domain" if !host.is_empty() && domain_matches(host, v) && best.map_or(true, |b| b.s("type") != "domain" || v.len() > b.s("value").len()) => best = Some(r), "geoip" if !cc.is_empty() && v.eq_ignore_ascii_case(cc) => best = best.or(Some(r)), _ => {}
        }
    }
    best
}
pub fn country_tlds(c: &str) -> Vec<String> { let c = c.to_lowercase(); if !is_cc(&c) { vec![] } else if c == "gb" { vec!["uk".into(), c] } else { vec![c] } }

// ---------- countries ----------
const REGIONS: &str = include_str!("regions.txt");
/// "IR" → "Iran"
pub fn region(c: &str) -> String { if c.len() == 2 { let u = c.to_uppercase(); if let Some(l) = REGIONS.lines().find(|l| l.starts_with(&u) && l.as_bytes()[2] == b' ') { return l[3..].to_string(); } } c.to_string() }
/// (code in small letters, name), by name
pub fn regions() -> impl Iterator<Item = (String, &'static str)> { REGIONS.lines().map(|l| (l[..2].to_lowercase(), &l[3..])) }
