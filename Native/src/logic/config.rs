//! Builds the engine's whole configuration: ways out, rules, DNS, blocks, statistics.
use super::common::*;
use super::json::*;
use super::parser::{server_mut, server_of, Res};
use super::text::file_name;
use std::collections::{HashMap, HashSet};

const PRIVATE: [&str; 12] = ["127.0.0.0/8", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "100.64.0.0/10", "224.0.0.0/4", "255.255.255.255/32", "::1/128", "fc00::/7", "fe80::/10", "ff00::/8"];
/// kinds of sites the Firewall page can block: names of lists inside geosite.dat
fn block_list(k: &str) -> &'static [&'static str] {
    match k { "adult" => &["category-porn"], "social" => &["category-social-media-!cn"], "games" => &["category-games"], "video" => &["youtube", "netflix", "twitch", "tiktok", "disney", "primevideo", "dailymotion", "vimeo", "hulu", "bilibili"], _ => &[] }
}
const XMUX_MANY: &str = "6-10";
fn xmux() -> Value { json!({ "maxConcurrency": XMUX_MANY, "hMaxRequestTimes": "600-900", "hMaxReusableSecs": "60-120", "hKeepAlivePeriod": 15 }) }

#[derive(Default, Clone)]
pub struct Opts {
    /// looked up before connecting: name → address
    pub host_ips: HashMap<String, String>,
    pub pins: HashMap<String, String>,
    pub udp_pool: Vec<Value>,
    pub lan_socks: i64,
    pub loop_name: String,
    /// "" | "yes" | "live": name lookups were moved to the VPN
    pub dns_vpn: String,
    /// V2Link's own dialer
    pub links: Option<Dialer>,
}
#[derive(Clone)]
pub struct Dialer { pub port: i64, pub pass: String, pub both: bool, pub loop_name: String, pub card: String }
struct Ctx<'a> { hosts: Map<String, Value>, alias: usize, o: &'a Opts }
impl<'a> Ctx<'a> { fn new(o: &'a Opts) -> Self { Ctx { hosts: Map::new(), alias: 0, o } } fn ip(&self, h: &str) -> Option<String> { self.o.host_ips.get(h).cloned() } }

fn is_cc_of(s: &Value) -> bool { s.s("routing") == "bypass-country" && is_cc(s.s("country")) }
fn host_of(addr: &str) -> String {
    let a = addr.split_once("://").map_or(addr, |x| x.1); let a = a.split('/').next().unwrap(); if let Some(r) = a.strip_prefix('[') { return r.split(']').next().unwrap().to_string(); }
    match a.rsplit_once(':') { Some((h, p)) if !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) && !h.contains(':') => h.to_string(), _ => a.to_string() }
}
/// a choice (one of the list, "system", or an address) → addresses for Xray
pub fn dns_addrs(s: &Value, v: &str, remote: bool) -> Vec<String> {
    if v.is_empty() || v == "system" || v == "localhost" { return vec!["localhost".into()]; }
    if let Some(p) = dns_find(s, v) {
        // both addresses of a service, also with encryption: they are asked side by side, and the first answer counts
        let (doh, a, b) = (p.s("doh"), p.s("v4.0"), p.s("v4.1")); if !(remote && s.at("dnsEncrypted") != &Value::Bool(false) && !doh.is_empty()) { return strings(p.a("v4")).into_iter().take(2).collect(); }
        let mut l = vec![doh.to_string()]; if !b.is_empty() && doh.contains(&format!("//{a}/")) { l.push(doh.replacen(a, b, 1)); } return l;
    }
    v.split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()).take(2).map(String::from).collect()
}
pub fn parse_hosts(t: &str) -> Map<String, Value> {
    let mut out = Map::new(); for line in t.lines() { let w: Vec<&str> = line.split('#').next().unwrap().split_whitespace().collect(); if w.len() < 2 { continue; } let (a, b) = if ip_literal(w[0]) { (w[1], w[0]) } else { (w[0], w[1]) }; if ip_literal(b) && !ip_literal(a) { out.insert(a.to_lowercase(), b.into()); } } out
}
pub fn mux_eligible(ob: &Value) -> bool { ["vless", "vmess", "trojan", "shadowsocks"].contains(&ob.s("protocol")) && !ob.b("settings.vnext.0.users.0.flow") && ob.s("streamSettings.network") != "xhttp" }
/// one warm connection to the server with every request inside it: no new handshake for each site
pub fn mux_active(s: &Value, p: &Value) -> bool { s.b("mux") && !p.b("noMux") && mux_eligible(p.at("outbound")) }
fn is_private(h: &str) -> bool {
    let l = h.to_lowercase(); if [".lan", ".local", ".internal", ".home.arpa"].iter().any(|x| l.ends_with(x)) || l == "localhost" || l == "::1" { return true; } if let Some(n) = ip4(&l) { let (a, b) = (n >> 24, n >> 16 & 255); return a == 127 || a == 10 || a == 192 && b == 168 || a == 172 && (16..32).contains(&b) || a == 169 && b == 254; }
    let b = l.as_bytes(); b.len() > 4 && b[0] == b'f' && (b[1] == b'c' || b[1] == b'd') && b[4] == b':'
}
/// VLESS without any encryption to a public address: Xray refuses it unless the user allows it
pub fn plain_vless(o: &Value) -> Option<String> {
    if o.s("protocol") != "vless" { return None; } let sec = o.s("streamSettings.security"); let enc = o.s("settings.vnext.0.users.0.encryption"); if !matches!(sec, "" | "none") || !matches!(enc, "" | "none") { return None; }
    let a = o.s("settings.vnext.0.address"); (!a.is_empty() && !is_private(a)).then(|| a.to_string())
}
/// XHTTP can download through a second server, with its own address and stream. Where it is written:
fn dl_path(ob: &Value) -> Option<&'static str> { ["streamSettings.xhttpSettings.extra.downloadSettings", "streamSettings.xhttpSettings.downloadSettings"].into_iter().find(|p| ob.b(&format!("{p}.address"))) }
fn sockopt(o: &mut Value, at: &str, k: &str, v: impl Into<Value>) { o.put(&format!("{at}.sockopt.{k}"), v); }
/// which server's certificate has to be remembered: host|port|name
pub fn pin_key(ob: &Value) -> Option<String> {
    let t = ob.at("streamSettings.tlsSettings"); if !t.b("allowInsecure") || t.b("pinnedPeerCertSha256") { return None; } let s = server_of(ob); if !s.b("address") || !s.b("port") { return None; } Some(format!("{}|{}|{}", s.s("address"), s.text("port"), t.s("serverName")))
}
fn pin_from_link(link: &str) -> Option<&str> {
    let l = link.to_ascii_lowercase(); for k in ["pcs=", "pinsha256="] { for (i, _) in l.match_indices(k) { if i > 0 && matches!(l.as_bytes()[i - 1], b'?' | b'&') { let v = &link[i + k.len()..]; let n = v.bytes().take_while(u8::is_ascii_hexdigit).count(); if n == 64 { return Some(&v[..64]); } } } } None
}

fn prepare(ob: &Value, tag: &str, s: &Value, profile: &Value, c: &mut Ctx) -> Res<Value> {
    let mut o = ob.clone(); o.put("tag", tag); let udp = ["hysteria", "wireguard"].contains(&o.s("protocol"));
    // the HTTP/2 transport is gone from Xray; its replacement is XHTTP "stream-one"
    if matches!(o.s("streamSettings.network"), "http" | "h2") {
        let h = o.del("streamSettings.httpSettings"); let mut x = json!({ "path": first(&[h.s("path"), "/"]), "mode": "stream-one" }); if h.b("host.0") { x.put("host", h.s("host.0")); } o.put("streamSettings.network", "xhttp"); o.put("streamSettings.xhttpSettings", x);
    }
    if let Some(plain) = plain_vless(&o) {
        if !s.b("allowPlainVless") { return Err("This server uses VLESS without TLS or REALITY, so its traffic is not encrypted. Xray refuses such servers by default. If you trust this server, turn on Settings → Connection → Allow unencrypted VLESS.".into()); }
        // reached through a private name that Xray's own DNS maps to the real address
        let alias = format!("v2link-{}.lan", c.alias); c.alias += 1; let real = c.ip(&plain).unwrap_or(plain); c.hosts.insert(alias.clone(), real.into()); o.put("settings.vnext.0.address", alias); sockopt(&mut o, "streamSettings", "domainStrategy", "UseIP"); o.del("streamSettings.sockopt.dialerProxy");
    } else {
        if s.b("fragment") && !udp { sockopt(&mut o, "streamSettings", "dialerProxy", "fragment"); }
        // The server's name was looked up before connecting, and Xray uses that address: faster, and in Whole PC mode the question
        // can’t end up inside the tunnel it is needed for. The same for XHTTP's second server.
        if o.s("protocol") == "wireguard" {
            for p in o.list("settings.peers") { let ep = p.s("endpoint").to_string(); if let Some((h, port)) = ep.rsplit_once(':') { if !ip_literal(h) { if let Some(ip) = c.ip(h) { p.put("endpoint", if ip.contains(':') { format!("[{ip}]:{port}") } else { format!("{ip}:{port}") }); } } } }
        } else {
            let a = server_of(&o).s("address").to_string(); if !a.is_empty() && !ip_literal(&a) { if let Some(ip) = c.ip(&a) { c.hosts.insert(a, ip.into()); sockopt(&mut o, "streamSettings", "domainStrategy", "UseIP"); } }
            if let Some(dl) = dl_path(&o) { let a = o.s(&format!("{dl}.address")).to_string(); if !ip_literal(&a) { if let Some(ip) = c.ip(&a) { c.hosts.insert(a, ip.into()); sockopt(&mut o, dl, "domainStrategy", "UseIP"); } } }
        }
    }
    // XHTTP runs many requests inside a few long connections, and Xray keeps each for up to an hour. When the network chokes one of
    // them, every new request lands in it and fails. Fresh connections every minute or two, spread over a few, keep that short.
    if o.s("streamSettings.network") == "xhttp" && o.has("streamSettings.xhttpSettings") {
        let mut places = vec!["streamSettings.xhttpSettings".to_string()]; if let Some(dl) = dl_path(&o) { if matches!(o.s(&format!("{dl}.network")), "" | "xhttp") { places.push(format!("{dl}.xhttpSettings")); } }
        for at in places { let x = o.slot(&at); if !x.is_object() { *x = json!({}); } if !x.b("xmux") && !x.b("extra.xmux") { x.put("extra.xmux", xmux()); } }
    }
    if o.at("streamSettings.tlsSettings").is_object() {
        if !o.b("streamSettings.tlsSettings.pinnedPeerCertSha256") { if let Some(p) = pin_from_link(profile.s("link")) { o.put("streamSettings.tlsSettings.pinnedPeerCertSha256", p); } }
        // Xray has no "allowInsecure" any more: the certificate the server showed when connecting is remembered instead
        if o.b("streamSettings.tlsSettings.allowInsecure") {
            let key = pin_key(&o); o.del("streamSettings.tlsSettings.allowInsecure");
            if !o.b("streamSettings.tlsSettings.pinnedPeerCertSha256") {
                match key.and_then(|k| c.o.pins.get(&k)) { Some(p) => o.put("streamSettings.tlsSettings.pinnedPeerCertSha256", p.clone()), None => return Err(if o.s("protocol") == "hysteria" {
                    "This Hysteria2 server uses a self-signed certificate (\"insecure\"). Xray can only accept it with the certificate's fingerprint: ask your provider for the pinSHA256 value and add it to the link."
                } else { "This server uses a self-signed certificate (\"allowInsecure\"), and V2Link could not read it to remember it. Check that the server is online and try again." }.into()) }
            }
        }
    }
    // Calls and games are not put inside the shared connection: a big download there would delay every voice packet behind it
    if s.b("mux") && !profile.b("noMux") && mux_eligible(&o) { o.put("mux", json!({ "enabled": true, "concurrency": s.num("muxConcurrency").map(|x| x as i64).filter(|x| *x != 0).unwrap_or(8), "xudpConcurrency": -1 })); }
    Ok(o)
}

/// 1.2.3.4-1.2.3.40 → networks. An IPv6 range only gives its two ends.
pub fn range_to_cidrs(v: &str) -> Vec<String> {
    let Some((a, b)) = v.split_once('-') else { return vec![v.to_string()] }; let (a, b) = (a.trim(), b.trim()); if a.contains(':') { return vec![format!("{a}/128"), format!("{b}/128")]; }
    let (Some(a), Some(b)) = (ip4(a), ip4(b)) else { return vec![] }; let (mut at, end) = (a as u64, b as u64); let mut out = vec![];
    while at <= end && out.len() < 256 { let mut n = if at == 0 { 32 } else { at.trailing_zeros().min(32) }; while at + (1u64 << n) - 1 > end { n -= 1; } out.push(format!("{}/{}", std::net::Ipv4Addr::from(at as u32), 32 - n)); at += 1u64 << n; } out
}
fn uniq(l: impl IntoIterator<Item = String>) -> Vec<String> { let mut seen = HashSet::new(); l.into_iter().filter(|x| seen.insert(x.clone())).collect() }
fn rule_key(r: &Value) -> Option<(&'static str, Vec<String>)> {
    let v = r.s("value"); Some(match r.s("type") {
        "domain" => ("domain", vec![format!("domain:{v}")]), "ip" => ("ip", range_to_cidrs(v)), "geosite" => ("domain", vec![format!("geosite:{v}")]), "geoip" => ("ip", vec![format!("geoip:{v}")]),
        "app" => { let n = file_name(v).to_string(); let f = file_name(r.s("path")).to_string(); let l = n.to_lowercase(); let mut a = vec![n, l.clone()]; if f.to_lowercase() == l { a.push(f); } ("process", uniq(a)) } _ => return None,
    })
}
fn field(k: &str, v: impl Into<Value>, to: &str) -> Value { let mut r = json!({ "type": "field" }); r.put(k, v); r.put("outboundTag", to); r }
fn fragment(s: &Value, strategy: Option<&str>) -> Value {
    let mut f = json!({ "tag": "fragment", "protocol": "freedom", "settings": { "fragment": { "packets": first(&[s.s("fragPackets"), "tlshello"]), "length": first(&[s.s("fragLength"), "100-200"]), "interval": first(&[s.s("fragInterval"), "10-20"]) } }, "streamSettings": { "sockopt": { "tcpNoDelay": true } } }); if let Some(x) = strategy { f.put("settings.domainStrategy", x); } f
}
/// "auto-3", "udp-0": one of a group
fn grouped(tag: &str, group: &str) -> bool { tag.strip_prefix(group).and_then(|r| r.strip_prefix('-')).map_or(false, |n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())) }
fn is_main(tag: &str) -> bool { tag == "proxy" || grouped(tag, "auto") }

/// st: { settings, profiles, firewall, exeNames }. profile: the chosen server; { auto, pool } for "best server", { none } for no server.
pub fn build(st: &Value, profile: &Value, opts: &Opts) -> Res<Value> {
    let s = st.at("settings"); let mut ctx = Ctx::new(opts); let c = &mut ctx; let tun = s.s("mode") == "tun"; let listen = if s.b("allowLan") { "0.0.0.0" } else { "127.0.0.1" }; let profiles = st.a("profiles"); let by_id = |id: &str| profiles.iter().find(|x| x.s("id") == id);
    let sniffing = json!({ "enabled": true, "destOverride": ["http", "tls", "quic"], "routeOnly": true }); let or = |k: &str, d: i64| Some(s.i(k)).filter(|x| *x != 0).unwrap_or(d); let probe = or("probePort", 10816); let metrics = or("metricsPort", 10813); let strategy = if s.b("dnsIpv6") { "UseIP" } else { "UseIPv4" };
    let mut inbounds = vec![
        json!({ "tag": "socks-in", "listen": listen, "port": s.i("socksPort"), "protocol": "socks", "settings": { "auth": "noauth", "udp": true }, "sniffing": sniffing }), json!({ "tag": "http-in", "listen": listen, "port": s.i("httpPort"), "protocol": "http", "settings": {}, "sniffing": sniffing }),
        // V2Link's own tests: one always uses the VPN, one never does
        json!({ "tag": "probe-vpn", "listen": "127.0.0.1", "port": probe, "protocol": "http", "settings": {}, "sniffing": sniffing }), json!({ "tag": "probe-direct", "listen": "127.0.0.1", "port": probe + 1, "protocol": "http", "settings": {}, "sniffing": sniffing }),
        // LAN Party's second way out, always through the server
        json!({ "tag": "mesh-in", "listen": "127.0.0.1", "port": probe + 2, "protocol": "socks", "settings": { "auth": "noauth", "udp": true } }),
    ];
    if tun {
        let six = s.b("tunIpv6"); let mut dns: Vec<&str> = s.s("tunDns").split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()).collect(); if dns.is_empty() { dns.push("1.1.1.1"); }
        let mut set = json!({ "name": "V2Link", "desc": "V2Link", "mtu": or("tunMtu", 1500), "gateway": if six { vec!["172.19.0.1/30", "fdfe:dcba:9876::1/126"] } else { vec!["172.19.0.1/30"] }, "dns": dns, "autoSystemRoutingTable": if six { vec!["0.0.0.0/0", "::/0"] } else { vec!["0.0.0.0/0"] }, "autoOutboundsInterface": "auto" });
        if s.b("tunLeak") { set.put("autoSystemWfpBlockLeak", json!(["dns", "misconfigtun"])); }
        // programs connect to addresses their DNS gave them. If that was a filtered one, the site's real name (from TLS) fixes it
        inbounds.push(json!({ "tag": "tun-in", "protocol": "tun", "settings": set, "sniffing": { "enabled": true, "destOverride": ["http", "tls", "quic"], "routeOnly": false } }));
    }

    // ---- ways out ----
    let pool = profile.b("auto"); let mut outbounds: Vec<Value> = vec![];
    if pool {
        let mut err = None; for (i, m) in profile.a("pool").iter().enumerate() { match prepare(m.at("outbound"), &format!("auto-{i}"), s, m, c) { Ok(o) => outbounds.push(o), Err(e) => { err.get_or_insert(e); } } } // servers that can’t be used here are left out
        if outbounds.is_empty() { return Err(err.unwrap_or("No servers to choose from".into())); }
    } else if profile.b("none") {
        // no server: DNS, blocks, rules, anti-filtering and shared connections, with your own address
        outbounds.push(json!({ "tag": "proxy", "protocol": "freedom", "settings": { "domainStrategy": strategy }, "streamSettings": { "sockopt": if s.b("fragment") { json!({ "dialerProxy": "fragment" }) } else { json!({ "tcpNoDelay": true }) } } }));
    } else { outbounds.push(prepare(profile.at("outbound"), "proxy", s, profile, c)?); }
    let off = |x: &Value| x.at("enabled") == &Value::Bool(false); let rules_on: Vec<&Value> = s.a("rules").iter().filter(|r| !off(r)).collect();
    let mut extra: Vec<String> = vec![]; let id = profile.s("id"); for r in &rules_on { let sid = r.s("serverId"); if r.s("action") == "proxy" && !sid.is_empty() && sid != id && !extra.iter().any(|x| x == sid) && by_id(sid).is_some() { extra.push(sid.into()); } }
    // calls and games can use their own server
    let mut udp: Option<(&str, String)> = None; let us = s.s("udpServer");
    if !us.is_empty() && s.s("routing") != "selected" {
        if us == "direct" { udp = Some(("outboundTag", "direct".into())); }
        else if us == "auto" { for (i, m) in opts.udp_pool.iter().take(12).enumerate() { if let Ok(o) = prepare(m.at("outbound"), &format!("udp-{i}"), s, m, c) { outbounds.push(o); udp = Some(("balancerTag", "voice".into())); } } }
        else if us != id && by_id(us).is_some() { if !extra.iter().any(|x| x == us) { extra.push(us.into()); } udp = Some(("outboundTag", format!("srv-{us}"))); }
    }
    for x in &extra { let p = by_id(x).unwrap(); outbounds.push(prepare(p.at("outbound"), &format!("srv-{x}"), s, p, c)?); }
    // direct connections use V2Link's DNS, never Windows' own: that may be filtered, or lead back into the tunnel
    outbounds.push(json!({ "tag": "direct", "protocol": "freedom", "settings": { "domainStrategy": strategy } })); outbounds.push(json!({ "tag": "block", "protocol": "blackhole" })); if tun { outbounds.push(json!({ "tag": "dns-out", "protocol": "dns", "settings": { "nonIPQuery": "reject" } })); }
    if opts.lan_socks > 0 { let mut o = json!({ "tag": "lan", "protocol": "socks", "settings": { "servers": [{ "address": "127.0.0.1", "port": opts.lan_socks }] } }); if tun && !opts.loop_name.is_empty() { sockopt(&mut o, "streamSettings", "interface", opts.loop_name.clone()); } outbounds.push(o); }
    if s.b("fragment") { outbounds.push(fragment(s, Some(strategy))); }

    // ---- rules: the first that matches wins ----
    let mut rules = vec![field("inboundTag", json!(["probe-vpn", "mesh-in"]), "proxy"), field("inboundTag", json!(["probe-direct"]), "direct")]; let fw = st.at("firewall");
    if tun {
        // Every DNS question of every program is answered here. ("live": they go to the server they were meant for, through the VPN. The engine's own lookups would hold on to the old way.)
        let mut q = field("inboundTag", json!(["tun-in"]), if opts.dns_vpn == "live" { "proxy" } else { "dns-out" }); q.put("port", "53"); rules.push(q);
        let mut q = field("inboundTag", json!(["tun-in"]), "direct"); q.put("process", json!(["xray-test.exe"])); rules.push(q); // server tests go straight out
        let mut q = field("inboundTag", json!(["tun-in"]), "block"); q.put("network", "udp"); q.put("port", "5353,5355"); rules.push(q); // Windows asks every card for devices at home; the real cards answer that
    }
    let blocked_ips: Vec<String> = fw.a("ips").iter().filter(|x| !off(x)).flat_map(|x| range_to_cidrs(x.s("value"))).collect();
    // the engine compares program names letter by letter, so every way a name was seen written goes in
    let spelled = |n: &str| { let l = n.to_lowercase(); let mut v = vec![n.to_string(), l.clone()]; if let Some(m) = st.at("exeNames").get(&l) { v.extend(strings(m.as_array().map_or(&[], |x| x))); } v };
    let blocked = uniq(fw.a("apps").iter().filter(|x| !off(x) && !x.s("path").contains('|')).flat_map(|x| { let mut v = vec![file_name(&first(&[x.s("path"), x.s("name")])).to_string()]; v.extend(strings(x.a("files"))); v }).filter(|x| !x.is_empty()).flat_map(|n| spelled(&n)));
    if !blocked.is_empty() { rules.push(field("process", blocked, "block")); } if !blocked_ips.is_empty() { rules.push(field("ip", blocked_ips.clone(), "block")); }
    // QUIC breaks partway on many servers. Rejected at once, browsers and chat apps use TCP
    if s.b("blockQuic") || tun && !s.b("tunQuic") { let mut q = field("network", "udp", "block"); q.put("port", "443"); rules.push(q); }
    if opts.lan_socks > 0 { rules.push(field("ip", json!(["10.77.0.0/16"]), "lan")); }
    rules.push(field("ip", json!(PRIVATE), "direct")); rules.push(field("domain", json!(["domain:localhost", "regexp:\\.local$", "regexp:\\.lan$"]), "direct"));
    let order = |r: &Value| match r.s("type") { "app" => 0, "domain" => 1, "ip" => 2, "geosite" => 3, _ => 4 }; let size = |r: &Value| r.s("value").split('/').nth(1).and_then(int).filter(|n| *n > 0).unwrap_or(32);
    let mut sorted = rules_on.clone(); sorted.sort_by(|a, b| order(a).cmp(&order(b)).then_with(|| match a.s("type") { "domain" => b.s("value").len().cmp(&a.s("value").len()), "ip" => size(b).cmp(&size(a)), _ => std::cmp::Ordering::Equal }));
    let mut need_ip = !blocked_ips.is_empty(); let (mut apps, mut known): (HashMap<String, usize>, HashSet<String>) = Default::default(); // which program a connection belongs to is the slowest question: asked once for each way, not for each program
    for r in sorted {
        let Some((k, v)) = rule_key(r) else { continue }; let tag = match r.s("action") { "block" => "block".to_string(), "direct" => "direct".into(), _ => if extra.iter().any(|x| x == r.s("serverId")) { format!("srv-{}", r.s("serverId")) } else { "proxy".into() } };
        if k == "process" { let names: Vec<String> = uniq(v.iter().flat_map(|n| spelled(n))).into_iter().filter(|x| known.insert(x.clone())).collect(); if names.is_empty() { continue; } match apps.get(&tag) { Some(i) => rules[*i].list("process").extend(names.into_iter().map(Value::from)), None => { apps.insert(tag.clone(), rules.len()); rules.push(field(k, names, &tag)); } } continue; }
        need_ip |= k == "ip"; rules.push(field(k, v, &tag));
    }
    if s.b("adblock") { rules.push(field("domain", json!(["geosite:category-ads-all"]), "block")); }
    let cats: Vec<String> = s.a("blockCats").iter().filter_map(|k| k.as_str()).flat_map(block_list).map(|n| format!("geosite:{n}")).collect(); if !cats.is_empty() { rules.push(field("domain", cats, "block")); }
    let cc = s.s("country").to_lowercase(); let tlds: Vec<String> = if is_cc_of(s) { country_tlds(&cc).iter().map(|t| format!("regexp:\\.{t}$")).collect() } else { vec![] };
    if !tlds.is_empty() { rules.push(field("domain", tlds.clone(), "direct")); rules.push(field("ip", json!([format!("geoip:{cc}")]), "direct")); need_ip = true; }
    if let Some((k, v)) = &udp { let mut r = json!({ "type": "field", "network": "udp" }); r.put(k, v.clone()); rules.push(r); }
    // Everything else. With rules by address the last one asks for an address too: a site's name then only reaches it after its address was
    // looked up and tried against those rules. So the strategy below is the same for every set of rules; a running engine can’t change it.
    rules.push(if s.s("routing") == "selected" { field("network", "tcp,udp", "direct") } else if need_ip { field("ip", json!(["0.0.0.0/0", "::/0"]), "proxy") } else { field("network", "tcp,udp", "proxy") });

    // ---- DNS: "remote" for sites that use the VPN, "direct" for the others. The shorter list gets the names ----
    let (remote, direct) = (dns_addrs(s, s.s("dnsRemote"), true), dns_addrs(s, s.s("dnsDirect"), false)); let names = |a: &str| rules_on.iter().filter(|r| r.s("action") == a && matches!(r.s("type"), "domain" | "geosite")).map(|r| format!("{}:{}", r.s("type"), r.s("value"))).collect::<Vec<_>>();
    let mut servers: Vec<Value> = vec![]; let only = |a: &String, d: &Vec<String>| json!({ "address": a, "domains": d, "skipFallback": true });
    if s.s("routing") == "selected" { let d = names("proxy"); if !d.is_empty() { servers.extend(remote.iter().map(|a| only(a, &d))); } servers.extend(direct.iter().map(|x| x.clone().into())); }
    else { let mut d = names("direct"); d.extend(tlds); if !d.is_empty() { servers.extend(direct.iter().map(|a| only(a, &d))); } servers.extend(remote.iter().map(|x| x.clone().into())); }
    let mut ask = vec![]; for a in direct.iter().filter(|a| *a != "localhost") { let h = host_of(a); let mut r = json!({ "type": "field", "inboundTag": ["dns-query"] }); if ip_literal(&h) { r.put("ip", json!([h])); } else { r.put("domain", json!([format!("full:{h}")])); } r.put("outboundTag", "direct"); ask.insert(0, r); }
    ask.push(field("inboundTag", json!(["dns-query"]), if s.at("dnsViaVpn") != &Value::Bool(false) || !opts.dns_vpn.is_empty() { "proxy" } else { "direct" })); ask.append(&mut rules); let mut rules = ask;
    if pool { for r in rules.iter_mut() { if r.s("outboundTag") == "proxy" { r.del("outboundTag"); r.put("balancerTag", "best"); } } }

    // Xray measures a group itself, by ping. For speed or calls V2Link tests and moves the choice through the API: nothing is cut.
    let mut balancers = vec![]; let mut subjects = vec![]; let voice = udp.as_ref().map_or(false, |u| u.0 == "balancerTag"); let bal = |tag: &str, group: &str, first: &str| json!({ "tag": tag, "selector": [group], "strategy": { "type": "leastPing" }, "fallbackTag": first });
    if pool { balancers.push(bal("best", "auto-", outbounds[0].s("tag"))); subjects.push("auto-"); } if voice { balancers.push(bal("voice", "udp-", outbounds.iter().find(|o| o.s("tag").starts_with("udp-")).unwrap().s("tag"))); subjects.push("udp-"); }
    let every = if matches!(s.s("autoBy"), "" | "ping") { or("autoEvery", 1).max(1) } else { 1 };
    let mut hosts = parse_hosts(s.s("dnsHosts")); hosts.extend(c.hosts.clone());
    let mut dns = json!({ "tag": "dns-query" }); if !hosts.is_empty() { dns.put("hosts", hosts); } // asked side by side: a server that doesn’t answer costs nothing. When nobody answers, yesterday's address is given at once
    merge(&mut dns, json!({ "servers": servers, "queryStrategy": strategy, "enableParallelQuery": true, "serveStale": true, "serveExpiredTTL": 86400 }));
    let mut cfg = json!({
        "api": { "tag": "api", "listen": format!("127.0.0.1:{}", metrics + 1), "services": ["HandlerService", "RoutingService"] }, "log": { "loglevel": first(&[s.s("logLevel"), "warning"]), "access": if s.b("accessLog") { "__ACCESS_LOG__" } else { "none" }, "dnsLog": false }, "stats": {},
        "metrics": { "tag": "metrics", "listen": format!("127.0.0.1:{metrics}") }, "policy": { "levels": { "0": { "statsUserUplink": false, "statsUserDownlink": false } }, "system": { "statsInboundUplink": true, "statsInboundDownlink": true, "statsOutboundUplink": true, "statsOutboundDownlink": true } },
        "inbounds": inbounds, "outbounds": outbounds, "dns": dns, "routing": { "domainStrategy": "IPIfNonMatch", "rules": rules },
    });
    if !balancers.is_empty() { cfg.put("routing.balancers", balancers); }
    if !subjects.is_empty() { cfg.put("observatory", json!({ "subjectSelector": subjects, "probeUrl": "https://www.gstatic.com/generate_204", "probeInterval": format!("{every}m"), "enableConcurrency": true })); }
    if s.b("hopServer") { add_hop(&mut cfg, profiles, s, profile, c)?; } if let Some(l) = &opts.links { apply_links(&mut cfg, l); } Ok(cfg)
}

// ---- changes while the engine runs ----
fn vias(o: &Value) -> Vec<String> { let mut v = vec![o.s("streamSettings.sockopt.dialerProxy").to_string()]; if let Some(d) = dl_path(o) { v.push(o.s(&format!("{d}.sockopt.dialerProxy")).into()); } v.retain(|x| !x.is_empty()); v }
#[derive(Debug, Clone)]
pub struct Plan { pub add: Vec<Value>, pub remove: Vec<String>, pub routing: Value, pub names: HashMap<String, String>, pub same: bool }
/// The engine takes new ways out and new rules through its API. A way that changed is added under a new name and the rules are pointed at it:
/// new connections use it, and what runs over the old one goes on to its end. None: this change needs a restart.
pub fn live_plan(old: &Value, next: &Value, names: &HashMap<String, String>, gen: u32, force: &[String]) -> Option<Plan> {
    let rest = |c: &Value| { let mut c = c.clone(); c.del("routing.rules"); c.del("outbounds"); c.del("dns"); c }; if !old.b("api") || rest(old) != rest(next) { return None; }
    let (was, will) = (old.a("outbounds"), next.a("outbounds")); let mut fresh: HashSet<String> = will.iter().filter(|o| { let t = o.s("tag"); was.iter().find(|x| x.s("tag") == t) != Some(o) || force.iter().any(|f| f == t) }).map(|o| o.s("tag").to_string()).collect();
    loop { let n = fresh.len(); for o in will { if vias(o).iter().any(|t| fresh.contains(t)) { fresh.insert(o.s("tag").into()); } } if fresh.len() == n { break; } }
    let gone: Vec<&str> = was.iter().map(|o| o.s("tag")).filter(|t| !will.iter().any(|o| o.s("tag") == *t)).collect(); let group = |t: &str| { let t = t.strip_prefix("s.").unwrap_or(t); grouped(t, "auto") || grouped(t, "udp") }; if fresh.iter().any(|t| group(t)) || gone.iter().any(|t| group(t)) { return None; } // groups are measured from the start
    let mut now = names.clone(); for t in &fresh { now.insert(t.clone(), format!("{t}~{gen}")); } for t in &gone { now.remove(*t); } let at = |t: &str| now.get(t).cloned().unwrap_or(t.to_string()); let mut add = vec![];
    for o in will.iter().filter(|o| fresh.contains(o.s("tag"))) {
        let mut x = o.clone(); if !inline_address(&mut x, next.at("dns.hosts")) { return None; } x.put("tag", at(o.s("tag"))); let mut places = vec!["streamSettings"]; places.extend(dl_path(&x)); for p in places { let k = format!("{p}.sockopt.dialerProxy"); if x.b(&k) { let v = at(x.s(&k)); x.put(&k, v); } } add.push(x);
    }
    let mut routing = next.at("routing").clone(); for r in routing.list("rules") { if r.b("outboundTag") { let t = at(r.s("outboundTag")); r.put("outboundTag", t); } }
    let used: HashSet<String> = will.iter().map(|o| at(o.s("tag"))).collect(); let remove: Vec<String> = was.iter().map(|o| names.get(o.s("tag")).cloned().unwrap_or(o.s("tag").into())).filter(|t| !used.contains(t) && t != "proxy").collect(); // the first one stays: the engine sends there what no rule could decide
    let same = add.is_empty() && remove.is_empty() && old.at("routing") == next.at("routing"); Some(Plan { add, remove, routing, names: now, same })
}
/// a running engine's list of known names can’t grow, so a server that is added later gets its address written into it
fn inline_address(o: &mut Value, hosts: &Value) -> bool {
    if ["freedom", "blackhole", "dns", "wireguard"].contains(&o.s("protocol")) { return true; }
    fn fix(name: &str, hosts: &Value, ss: &mut Value) -> Option<String> {
        let h = hosts.get(name)?; let ip = if let Some(s) = h.as_str() { s.to_string() } else { h.s("0").to_string() }; if ip.is_empty() { return None; }
        // what the engine took from the name has to be said now
        if ss.s("security") == "tls" && !ss.b("tlsSettings.serverName") { ss.put("tlsSettings.serverName", name); } let sni = first(&[ss.s("tlsSettings.serverName"), ss.s("realitySettings.serverName")]); let net = ss.s("network").to_string();
        if let Some(own) = match net.as_str() { "ws" => Some("wsSettings"), "httpupgrade" => Some("httpupgradeSettings"), "xhttp" => Some("xhttpSettings"), "splithttp" => Some("splithttpSettings"), _ => None } { if !(net.ends_with("http") && !sni.is_empty()) && !ss.b(&format!("{own}.host")) && !ss.b(&format!("{own}.headers.Host")) && !ss.b(&format!("{own}.headers.host")) { ss.put(&format!("{own}.host"), name); } }
        if net == "grpc" && !ss.b("grpcSettings.authority") { ss.put("grpcSettings.authority", first(&[&sni, name])); } ss.del("sockopt.domainStrategy"); Some(ip)
    }
    let name = server_of(o).s("address").to_string(); if !name.is_empty() && !ip_literal(&name) { let mut ss = o.at("streamSettings").clone(); let Some(ip) = fix(&name, hosts, &mut ss) else { return false }; if o.has("streamSettings") { o.put("streamSettings", ss); } server_mut(o).put("address", ip); }
    if let Some(d) = dl_path(o) { let name = o.s(&format!("{d}.address")).to_string(); if !ip_literal(&name) { let mut ss = o.at(d).clone(); let Some(ip) = fix(&name, hosts, &mut ss) else { return false }; ss.put("address", ip); o.put(d, ss); } } true
}

/// servers that talk UDP themselves can’t be reached through another program
fn over_udp(o: &Value) -> bool { ["hysteria", "hysteria2", "wireguard"].contains(&o.s("protocol")) || o.s("streamSettings.network") == "kcp" }
/// Double VPN: every connection to the server is made from inside a first one. That one sees who you are, the second what you open.
fn add_hop(cfg: &mut Value, profiles: &[Value], s: &Value, profile: &Value, c: &mut Ctx) -> Res<()> {
    let Some(hop) = profiles.iter().find(|x| x.s("id") == s.s("hopServer")) else { return Ok(()) }; if hop.s("id") == profile.s("id") || profile.b("none") { return Ok(()); } let mut n = 0;
    for o in cfg.list("outbounds") { if is_main(o.s("tag")) && !over_udp(o) { sockopt(o, "streamSettings", "dialerProxy", "hop"); if let Some(d) = dl_path(o) { sockopt(o, d, "dialerProxy", "hop"); } n += 1; } }
    if n == 0 { return Err("Double VPN does not work with this server: it uses UDP. Choose another server, or turn Double VPN off.".into()); }
    let mut s = s.clone(); s.put("mux", false); let o = prepare(hop.at("outbound"), "hop", &s, hop, c)?; cfg.list("outbounds").push(o); if !c.hosts.is_empty() { let h = cfg.slot("dns.hosts"); if !h.is_object() { *h = json!({}); } merge(h, Value::Object(c.hosts.clone())); } Ok(())
}

// ---- several internet connections ----
/// Every connection to a server goes through V2Link's own dialer (road.rs), so it can choose the network card, try the other one when the first doesn’t
/// answer, and keep the ping low. The user name says what it is for: v = VPN, u = only uploads, s = steady (calls, games, DNS), d = without the VPN, t = a test.
fn roads(l: &Dialer, kinds: &str) -> Vec<Value> {
    kinds.chars().map(|k| { let mut o = json!({ "tag": format!("road-{k}"), "protocol": "socks", "settings": { "servers": [{ "address": "127.0.0.1", "port": l.port, "users": [{ "user": k.to_string(), "pass": l.pass }] }] } }); if !l.loop_name.is_empty() { sockopt(&mut o, "streamSettings", "interface", l.loop_name.clone()); } o }).collect()
}
/// Answers that stream for minutes over one connection, and remote sessions: with two lines they prefer the steadier one
fn steady() -> [Value; 2] { let d = ["anthropic.com", "claude.ai", "claude.com", "claudeusercontent.com", "openai.com", "chatgpt.com", "cursor.sh", "githubcopilot.com", "generativelanguage.googleapis.com"].map(|d| format!("domain:{d}")); [json!({ "domain": d }), json!({ "port": "22,3389" })] }
fn apply_links(cfg: &mut Value, l: &Dialer) {
    fn via(o: &mut Value, k: char) {
        let dl = dl_path(o); let set = |o: &mut Value, at: &str, k: char| sockopt(o, at, "dialerProxy", format!("road-{k}"));
        if o.b("streamSettings.sockopt.dialerProxy") { if let Some(d) = dl { if !o.b(&format!("{d}.sockopt.dialerProxy")) { set(o, d, k); } } return; } // goes through "fragment" or "hop", and those use the dialer
        set(o, "streamSettings", if dl.is_some() && k == 'v' { 'u' } else { k }); if let Some(d) = dl { set(o, d, k); }
    }
    // Many streams inside one connection would all use the line it happens to use. With two lines they are spread over several.
    fn spread(o: &mut Value, n: i64) {
        let mut at = vec![]; if o.s("streamSettings.network") == "xhttp" { at.push("streamSettings.xhttpSettings.extra.xmux".to_string()); } if let Some(d) = dl_path(o) { at.push(format!("{d}.xhttpSettings.extra.xmux")); }
        for p in at { if o.s(&format!("{p}.maxConcurrency")) == XMUX_MANY { let mut x = json!({ "maxConnections": n }); let mut old = o.at(&p).clone(); old.del("maxConcurrency"); merge(&mut x, old); o.put(&p, x); } }
        if o.b("mux.enabled") { let c = o.i("mux.concurrency"); o.put("mux.concurrency", if c == 0 { 2 } else { c.min(2) }); }
    }
    let mut calls: Vec<Value> = vec![];
    for o in cfg.list("outbounds") {
        let tag = o.s("tag").to_string(); if ["blackhole", "dns", "loopback"].contains(&o.s("protocol")) || tag == "lan" { continue; } if over_udp(o) { if !l.card.is_empty() { sockopt(o, "streamSettings", "interface", l.card.clone()); } continue; }
        if l.both && is_main(&tag) { let mut t = o.clone(); t.put("tag", format!("s.{tag}")); via(&mut t, 's'); spread(o, 8); spread(&mut t, 4); calls.push(t); } via(o, if tag == "direct" { 'd' } else if tag.starts_with("srv-") || grouped(&tag, "udp") { 's' } else { 'v' });
    }
    // Name lookups without the VPN are asked by the engine itself: while "Prevent DNS leaks" is on, Windows lets no other program ask
    let is_ask = |r: &Value| r.a("inboundTag").iter().any(|t| t == "dns-query") && r.s("outboundTag") == "direct";
    if cfg.a("routing.rules").iter().any(is_ask) { let set = cfg.a("outbounds").iter().find(|o| o.s("tag") == "direct").map(|o| o.at("settings").clone()).unwrap_or(json!({})); cfg.list("outbounds").push(json!({ "tag": "dns-way", "protocol": "freedom", "settings": set })); for r in cfg.list("routing.rules") { if is_ask(r) { r.put("outboundTag", "dns-way"); } } }
    // while downloads are shared, calls, games, DNS and V2Link's own tests keep to the steadier card
    if !calls.is_empty() {
        let best = cfg.a("routing.balancers").iter().find(|x| x.s("tag") == "best").cloned(); let to = |mut r: Value| { r.del("outboundTag"); r.del("balancerTag"); if best.is_some() { r.put("balancerTag", "s.best"); } else { r.put("outboundTag", "s.proxy"); } r };
        if let Some(b) = &best { let mut b = b.clone(); b.put("tag", "s.best"); b.put("selector", json!(["s.auto-"])); let f = format!("s.{}", b.s("fallbackTag")); b.put("fallbackTag", f); cfg.list("routing.balancers").push(b); }
        let mut rules = vec![];
        for r in cfg.a("routing.rules") {
            if r.s("outboundTag") == "proxy" || r.s("balancerTag") == "best" {
                let rest = if r.a("ip").len() == 2 && r.s("ip.0") == "0.0.0.0/0" { json!({ "type": "field" }) } else { r.clone() }; if !rest.b("inboundTag") && !rest.b("domain") && !rest.b("ip") { for x in steady() { let mut q = rest.clone(); merge(&mut q, x); rules.push(to(q)); } }
                if r.s("network") != "tcp" { if r.a("inboundTag").iter().any(|t| ["probe-vpn", "mesh-in", "dns-query"].contains(&t.as_str().unwrap_or(""))) { rules.push(to(r.clone())); continue; } let mut q = r.clone(); q.put("network", "udp"); rules.push(to(q)); }
            }
            rules.push(r.clone());
        }
        rules.push(to(json!({ "type": "field", "network": "udp" }))); cfg.put("routing.rules", rules); cfg.list("outbounds").append(&mut calls); if cfg.has("observatory") { cfg.list("observatory.subjectSelector").push("s.auto-".into()); }
    }
    cfg.list("outbounds").extend(roads(l, "vusd"));
}
/// tests use the steady connection too, not whatever Windows would pick
fn test_road(out: &mut Vec<Value>, l: &Dialer) {
    for o in out.iter_mut() { if over_udp(o) || o.s("protocol") == "blackhole" { continue; } if !o.b("streamSettings.sockopt.dialerProxy") { sockopt(o, "streamSettings", "dialerProxy", "road-t"); } if let Some(d) = dl_path(o) { if !o.b(&format!("{d}.sockopt.dialerProxy")) { sockopt(o, d, "dialerProxy", "road-t"); } } } out.extend(roads(l, "t"));
}
fn small(inbounds: Vec<Value>, outbounds: Vec<Value>, rules: Vec<Value>, c: &Ctx) -> Value { let mut dns = json!({ "servers": ["localhost"] }); if !c.hosts.is_empty() { dns.put("hosts", c.hosts.clone()); } json!({ "log": { "loglevel": "warning", "access": "none" }, "inbounds": inbounds, "outbounds": outbounds, "dns": dns, "routing": { "domainStrategy": "AsIs", "rules": rules } }) }
/// Server tests: one port for each server, going straight to it → (config, [{ id, socks | error }])
pub fn build_bench(st: &Value, list: &[Value], base: i64, opts: &Opts) -> (Value, Vec<Value>) {
    let mut s = st.at("settings").clone(); s.put("mux", false); let mut c = Ctx::new(opts); let (mut inb, mut out, mut rules, mut ports) = (vec![], vec![], vec![], vec![]);
    for (i, p) in list.iter().enumerate() {
        match prepare(p.at("outbound"), &format!("b-{i}"), &s, p, &mut c) { Ok(o) => { out.push(o); inb.push(json!({ "tag": format!("bs-{i}"), "listen": "127.0.0.1", "port": base + i as i64, "protocol": "socks", "settings": { "auth": "noauth", "udp": true } })); rules.push(field("inboundTag", json!([format!("bs-{i}")]), &format!("b-{i}"))); ports.push(json!({ "id": p.s("id"), "socks": base + i as i64 })); } Err(e) => ports.push(json!({ "id": p.s("id"), "error": e })) }
    }
    if s.b("fragment") { out.push(fragment(&s, None)); } out.push(json!({ "tag": "direct", "protocol": "freedom" })); if let Some(l) = &opts.links { test_road(&mut out, l); } (small(inb, out, rules, &c), ports)
}
/// one server with different settings side by side, to find out which suit this line
pub fn build_tune(st: &Value, profile: &Value, sets: &[Value], base: i64, opts: &Opts) -> Res<Value> {
    let mut c = Ctx::new(opts); let (mut inb, mut out, mut rules) = (vec![], vec![], vec![]);
    for (i, set) in sets.iter().enumerate() { let mut s = st.at("settings").clone(); merge(&mut s, set.clone()); let mut p = profile.clone(); if set.as_object().map_or(false, |m| !m.is_empty()) { p.put("noMux", false); } out.push(prepare(profile.at("outbound"), &format!("t-{i}"), &s, &p, &mut c)?); inb.push(json!({ "tag": format!("ti-{i}"), "listen": "127.0.0.1", "port": base + i as i64, "protocol": "http", "settings": {} })); rules.push(field("inboundTag", json!([format!("ti-{i}")]), &format!("t-{i}"))); }
    if st.b("settings.fragment") { out.push(fragment(st.at("settings"), None)); } if let Some(l) = &opts.links { test_road(&mut out, l); } Ok(small(inb, out, rules, &c))
}
pub const BYPASS: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.2*;172.30.*;172.31.*;192.168.*;169.254.*;<local>";
/// every server name that has to be looked up before connecting
pub fn server_hosts(st: &Value, profile: &Value) -> Vec<String> {
    let mut obs: Vec<&Value> = if profile.b("auto") { profile.a("pool").iter().map(|m| m.at("outbound")).collect() } else { vec![profile.at("outbound")] };
    for r in st.a("settings.rules") { if r.at("enabled") != &Value::Bool(false) && r.s("action") == "proxy" && r.b("serverId") { if let Some(p) = st.a("profiles").iter().find(|x| x.s("id") == r.s("serverId")) { obs.push(p.at("outbound")); } } }
    let mut out = vec![]; for o in obs { if o.s("protocol") == "wireguard" { for p in o.a("settings.peers") { if let Some((h, _)) = p.s("endpoint").rsplit_once(':') { out.push(h.to_string()); } } } else { out.push(server_of(o).s("address").to_string()); } if let Some(d) = dl_path(o) { out.push(o.s(&format!("{d}.address")).into()); } }
    uniq(out).into_iter().filter(|h| !h.is_empty() && !ip_literal(h) && !h.ends_with(".lan")).collect()
}
