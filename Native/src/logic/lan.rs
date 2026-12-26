//! Networks with their own host, built on Xray. One PC hosts (the internet has to reach it), friends join with an invite. Every member gets an
//! address 10.77.<net>.<n>: the host .1, members .2, .3, … Members reach the host and each other through the host; the host reaches members
//! through VLESS reverse tunnels, for which each member has a second id.
use super::common::rnd;
use super::json::*;
use super::parser::Res;
use super::text::{b64decode, b64encode, encode, form};
use crate::engine::tls::{hex, random};

const HOME: [&str; 7] = ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "100.64.0.0/10", "fc00::/7", "fe80::/10"];
const LOCAL: [&str; 3] = ["lan-tun", "lan-socks", "lan-http"];
pub fn ip_of(net: i64, n: i64) -> String { format!("10.77.{net}.{n}") }
pub fn new_net() -> i64 { 2 + (rnd() % 250) as i64 }
pub fn new_port() -> i64 { 20_000 + (rnd() % 40_000) as i64 }
pub fn uuid() -> String { let mut b = random::<16>(); b[6] = b[6] & 15 | 0x40; b[8] = b[8] & 63 | 0x80; let h = hex(&b); format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]) }
pub fn b64url(b: &[u8]) -> String { b64encode(b).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string() }
/// a setting that is on unless it was switched off
fn on(v: &Value, k: &str) -> bool { v.at(k) != &Value::Bool(false) }

pub fn invite(h: &Value, m: &Value, addr: &str) -> String { format!("v2lan://{}", b64url(json!({ "v": 1, "n": first(&[h.s("name"), "V2Link LAN"]), "a": addr, "p": h.i("port"), "u": m.s("uuid"), "r": m.s("ruuid"), "k": h.s("publicKey"), "s": h.s("shortId"), "h": h.s("sni"), "net": h.i("net"), "me": m.i("n"), "mp": h.i("metricsPort"), "inet": h.b("shareInternet") }).to_string().as_bytes())) }
pub fn read_invite(t: &str) -> Res<Value> {
    let i = t.find("v2lan://").ok_or("This is not a V2Link LAN invite. It starts with v2lan://")?; let c: String = t[i + 8..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect(); let j: Value = b64decode(&c).and_then(|x| serde_json::from_str(&x).ok()).ok_or("The invite is damaged. Ask your friend to copy it again.")?;
    if ["a", "p", "u", "k", "net", "me"].iter().any(|k| !j.b(k)) { return Err("The invite is incomplete. Ask your friend to copy it again.".into()); }
    Ok(json!({ "name": j.s("n"), "addr": j.s("a"), "port": j.i("p"), "uuid": j.s("u"), "ruuid": j.s("r"), "pbk": j.s("k"), "sid": j.s("s"), "sni": first(&[j.s("h"), "www.microsoft.com"]), "net": j.i("net"), "me": j.i("me"), "metricsPort": j.i("mp"), "inet": j.b("inet") }))
}
/// the host's internet as a VPN server: a normal link, for V2Link or any Xray app
fn link(id: &str, addr: &str, port: i64, sni: &str, pbk: &str, sid: &str, name: &str) -> String { let a = if addr.contains(':') { format!("[{addr}]") } else { addr.into() }; let q = [("encryption", "none"), ("security", "reality"), ("sni", sni), ("fp", "chrome"), ("pbk", pbk), ("sid", sid), ("type", "tcp")].map(|(k, v)| (k, v.to_string())); format!("vless://{id}@{a}:{port}?{}#{}", form(&q), encode(name)) }
pub fn vpn_link(h: &Value, m: &Value, addr: &str) -> String { link(m.s("uuid"), addr, h.i("port"), h.s("sni"), h.s("publicKey"), h.s("shortId"), &format!("{} · {}", first(&[h.s("name"), "LAN"]), first(&[m.s("name"), "friend"]))) }
pub fn joined_link(j: &Value) -> String { link(j.s("uuid"), j.s("addr"), j.i("port"), j.s("sni"), j.s("pbk"), j.s("sid"), &format!("{} (internet)", first(&[j.s("name"), "LAN"]))) }

fn to_host(j: &Value, tag: String, back: Option<String>) -> Value {
    let mut s = json!({ "address": j.s("addr"), "port": j.i("port"), "id": j.s(if back.is_some() { "ruuid" } else { "uuid" }), "encryption": "none" }); if let Some(b) = &back { s.put("reverse", json!({ "tag": b })); }
    let mut o = json!({ "tag": tag, "protocol": "vless", "settings": s, "streamSettings": { "network": "tcp", "security": "reality", "realitySettings": { "serverName": j.s("sni"), "publicKey": j.s("pbk"), "shortId": j.s("sid"), "fingerprint": "chrome" } } }); if back.is_none() { o.put("mux", json!({ "enabled": true, "concurrency": 8, "xudpConcurrency": 16 })); } o // one warm connection for all traffic to the network
}
/// lan: { host, joined }; ports: SOCKS, HTTP, counters; private: V2Link's own ports, which members must not reach
pub fn build(lan: &Value, ports: [i64; 3], private: &[i64], tun: bool) -> Value {
    let host = Some(lan.at("host")).filter(|h| h.b("enabled")); let mut ins = vec![json!({ "tag": "lan-socks", "listen": "127.0.0.1", "port": ports[0], "protocol": "socks", "settings": { "auth": "noauth", "udp": true } }), json!({ "tag": "lan-http", "listen": "127.0.0.1", "port": ports[1], "protocol": "http", "settings": {} })]; let (mut outs, mut rules, mut nets) = (vec![], vec![], vec![]);
    let own = private.iter().filter(|p| **p > 0).map(|p| p.to_string()).collect::<Vec<_>>().join(","); let rule = |tags: Value, ip: Value, port: &str, out: &str| { let mut r = json!({ "type": "field", "inboundTag": tags }); if !ip.is_null() { r.put("ip", ip); } if !port.is_empty() { r.put("port", port); } r.put("outboundTag", out); r }; let guard = |rules: &mut Vec<Value>, tag: &str, ip: &str| if !own.is_empty() { rules.push(rule(json!([tag]), json!([format!("{ip}/32")]), &own, "block")); }; let from: Vec<&str> = ["lan-in"].into_iter().chain(LOCAL).collect();
    if let Some(h) = host {
        let net = h.i("net"); nets.push((net, 1)); let members: Vec<&Value> = h.a("members").iter().filter(|m| on(m, "enabled")).collect(); let clients: Vec<Value> = members.iter().flat_map(|m| { let n = m.i("n"); let mut l = vec![json!({ "id": m.s("uuid"), "email": format!("m{n}") })]; if m.b("ruuid") { l.push(json!({ "id": m.s("ruuid"), "email": format!("r{n}"), "reverse": { "tag": format!("portal-{n}") } })); } l }).collect();
        ins.push(json!({ "tag": "lan-in", "listen": first(&[h.s("listen"), "0.0.0.0"]), "port": h.i("port"), "protocol": "vless", "settings": { "decryption": "none", "clients": clients }, "streamSettings": { "network": "tcp", "security": "reality", "realitySettings": { "target": format!("{}:443", h.s("sni")), "serverNames": [h.s("sni")], "privateKey": h.s("privateKey"), "shortIds": [h.s("shortId")] } } }));
        guard(&mut rules, "lan-in", &ip_of(net, 1)); rules.push(rule(json!(from), json!([format!("{}/32", ip_of(net, 1))]), "", "to-me")); for m in &members { rules.push(rule(json!(from), json!([format!("{}/32", ip_of(net, m.i("n")))]), "", &format!("portal-{}", m.i("n")))); } // the host itself, then each member (through its reverse tunnel)
        rules.push(rule(json!(["lan-in"]), json!([format!("10.77.{net}.0/24"), "127.0.0.0/8", "::1/128"]), "", "block")); rules.push(rule(json!(["lan-in"]), json!(HOME), "", if h.b("shareLan") { "direct" } else { "block" })); rules.push(rule(json!(["lan-in"]), Value::Null, "", if h.b("shareInternet") { "direct" } else { "block" })); // the home network and the internet are each shared only when allowed
    }
    for (i, j) in lan.a("joined").iter().filter(|j| on(j, "enabled")).enumerate() {
        let (net, me) = (j.i("net"), j.i("me")); if host.map_or(false, |h| h.i("net") == net) { continue; } nets.push((net, me)); outs.push(to_host(j, format!("lan-j{i}"), None));
        if on(j, "exposeMe") && j.b("ruuid") { let b = format!("back-j{i}"); outs.push(to_host(j, format!("rev-j{i}"), Some(b.clone()))); guard(&mut rules, &b, &ip_of(net, me)); rules.push(rule(json!([b]), json!([format!("{}/32", ip_of(net, me))]), "", "to-me")); rules.push(rule(json!([b]), Value::Null, "", "block")); } // this PC's reverse tunnel at the host
        rules.push(rule(json!(LOCAL), json!([format!("{}/32", ip_of(net, me))]), "", "to-me")); rules.push(rule(json!(LOCAL), json!([format!("10.77.{net}.0/24")]), "", &format!("lan-j{i}")));
    }
    rules.push(rule(json!(LOCAL), Value::Null, "", "block")); if tun && !nets.is_empty() { ins.push(json!({ "tag": "lan-tun", "protocol": "tun", "settings": { "name": "V2Link LAN", "desc": "V2Link LAN", "mtu": 1400, "gateway": nets.iter().map(|n| format!("{}/24", ip_of(n.0, n.1))).collect::<Vec<_>>(), "autoSystemRoutingTable": nets.iter().map(|n| format!("10.77.{}.0/24", n.0)).collect::<Vec<_>>(), "autoOutboundsInterface": "auto" } })); }
    outs.insert(0, json!({ "tag": "block", "protocol": "blackhole" })); outs.push(json!({ "tag": "direct", "protocol": "freedom" })); outs.push(json!({ "tag": "to-me", "protocol": "freedom", "settings": { "redirect": "127.0.0.1:0", "finalRules": [{ "action": "allow", "ip": ["127.0.0.1"] }] } })); // the first one is the default: a dead end, so nothing leaves through a tunnel by accident
    json!({ "log": { "loglevel": "warning", "access": "none" }, "stats": {}, "metrics": { "tag": "metrics", "listen": format!("127.0.0.1:{}", ports[2]) }, "policy": { "levels": { "0": { "statsUserUplink": true, "statsUserDownlink": true } }, "system": { "statsOutboundUplink": true, "statsOutboundDownlink": true } }, "inbounds": ins, "outbounds": outs, "routing": { "domainStrategy": "AsIs", "rules": rules } })
}
