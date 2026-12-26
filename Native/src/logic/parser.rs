//! Reads share links, subscriptions and JSON configs into Xray outbounds, and writes links.
use super::json::*;
use super::text::*;

pub type Res<T> = Result<T, String>;
fn list(s: &str) -> Vec<String> { s.split(',').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect() }

struct Url { user: String, host: String, port: i64, params: Value, name: String }
/// scheme://user@host:port/?query#name. ports: "443,20000-30000" is fine too
fn split_url(link: &str, ports: bool) -> Option<(Option<String>, String, String, String, String)> {
    let rest = link.trim().split_once("://")?.1;
    let (user, rest) = match rest.split_once('@') { Some((u, r)) => (Some(u.to_string()), r), None => (None, rest) };
    let end = if rest.starts_with('[') { rest.find(']')? + 1 } else { rest.find(|c| ":/?#".contains(c)).unwrap_or(rest.len()) };
    let (host, rest) = rest.split_at(end); if host.is_empty() { return None; }
    let (port, rest) = match rest.strip_prefix(':') { Some(r) => { let n = r.find(|c: char| !(c.is_ascii_digit() || ports && ",-".contains(c))).unwrap_or(r.len()); if n == 0 { return None; } r.split_at(n) } None => ("", rest) };
    let rest = rest.strip_prefix('/').unwrap_or(rest); let (before, name) = match rest.split_once('#') { Some((b, n)) => (b, n), None => (rest, "") };
    if !before.is_empty() && !before.starts_with('?') { return None; }
    Some((user, host.trim_start_matches('[').trim_end_matches(']').to_string(), port.to_string(), before.trim_start_matches('?').to_string(), decode_or(name)))
}
fn query(q: &str, key: impl Fn(String) -> String) -> Value { let mut m = Map::new(); for (k, v) in form_decode(q) { m.insert(key(k), v.into()); } Value::Object(m) }
fn parse_url(link: &str) -> Res<Url> {
    let (user, host, port, q, name) = split_url(link, false).filter(|x| x.0.is_some() && !x.2.is_empty()).ok_or("Invalid link format")?;
    Ok(Url { user: decode_or(&user.unwrap()), host, port: int(&port).unwrap_or(0), params: query(&q, |k| k), name })
}

/// o: network, security, sni, fp, alpn, pbk, sid, spx, path, host, serviceName, authority, mode, headerType, seed, extra, allowInsecure, pcs, vcn, address
pub fn build_stream(o: &Value) -> Value {
    let or = |a: &str, b: &str| if a.is_empty() { b.to_string() } else { a.to_string() };
    let mut net = or(o.s("network"), "tcp").to_lowercase(); net = match net.as_str() { "raw" => "tcp", "h2" => "http", "splithttp" => "xhttp", "mkcp" => "kcp", x => x }.to_string();
    let mut sec = or(o.s("security"), "none").to_lowercase(); if sec == "xtls" { sec = "tls".into(); } if sec == "0" { sec = "none".into(); }
    let mut ss = json!({ "network": net, "security": sec }); let hosts = list(o.s("host")); let first_host = hosts.first().cloned().unwrap_or_default(); let path = or(o.s("path"), "/");
    if sec == "tls" {
        ss.put("tlsSettings", clean(json!({ "serverName": first(&[o.s("sni"), &first_host, o.s("address")]), "fingerprint": o.s("fp"), "alpn": list(o.s("alpn")), "allowInsecure": if o.b("allowInsecure") { Value::Bool(true) } else { Value::Null },
            "pinnedPeerCertSha256": o.s("pcs"), "verifyPeerCertByName": o.s("vcn") })));
    } else if sec == "reality" {
        ss.put("realitySettings", clean(json!({ "serverName": first(&[o.s("sni"), &first_host]), "fingerprint": or(o.s("fp"), "chrome"), "publicKey": o.s("pbk"), "shortId": o.s("sid"), "spiderX": o.s("spx") })));
    }
    match net.as_str() {
        "tcp" => if o.s("headerType") == "http" { ss.put("tcpSettings", json!({ "header": { "type": "http", "request": { "path": [path], "headers": clean(json!({ "Host": hosts })) } } })); },
        "ws" => ss.put("wsSettings", clean(json!({ "path": path, "host": first_host }))),
        "grpc" => ss.put("grpcSettings", clean(json!({ "serviceName": first(&[o.s("serviceName"), o.s("path")]), "multiMode": if o.s("mode") == "multi" { Value::Bool(true) } else { Value::Null }, "authority": o.s("authority") }))),
        "http" => ss.put("httpSettings", clean(json!({ "path": path, "host": hosts }))),
        "httpupgrade" => ss.put("httpupgradeSettings", clean(json!({ "path": path, "host": first_host }))),
        "xhttp" => {
            let extra = match o.at("extra") { Value::String(s) if !s.is_empty() => serde_json::from_str(s).unwrap_or(Value::Null), Value::Object(m) => Value::Object(m.clone()), _ => Value::Null };
            ss.put("xhttpSettings", clean(json!({ "path": path, "host": first_host, "mode": or(o.s("mode"), "auto"), "extra": extra })));
        }
        "kcp" => ss.put("kcpSettings", clean(json!({ "header": { "type": or(o.s("headerType"), "none") }, "seed": o.s("seed") }))),
        _ => {}
    }
    ss
}
fn stream_from_params(p: &Value, address: &str) -> Value {
    let mut o = p.clone(); let yes = |k: &str| matches!(p.s(k), "1" | "true");
    o.put("address", address); o.put("network", first(&[p.s("type"), p.s("net"), "tcp"])); o.put("sni", first(&[p.s("sni"), p.s("peer")])); o.put("allowInsecure", yes("allowInsecure") || p.s("insecure") == "1");
    o.put("pcs", first(&[p.s("pcs"), p.s("pinSHA256"), p.s("pinsha256"), p.s("pinnedPeerCertSha256")])); o.put("vcn", first(&[p.s("vcn"), p.s("verifyPeerCertByName")])); build_stream(&o)
}
fn profile(name: String, protocol: &str, address: &str, port: Value, outbound: Value) -> Value {
    let name = if name.is_empty() { format!("{address}:{}", say(&port)) } else { name }; json!({ "name": name, "protocol": protocol, "address": address, "port": port, "outbound": outbound })
}

fn parse_vmess(link: &str) -> Res<Value> {
    let bad = || "Unreadable vmess link".to_string(); let body = link["vmess://".len()..].split('#').next().unwrap();
    let j: Value = serde_json::from_str(&b64decode(body).ok_or_else(bad)?).map_err(|_| bad())?; if !j.is_object() { return Err(bad()); }
    let (add, port) = (j.text("add"), opt(int(&j.text("port")))); let grpc = j.s("net") == "grpc"; let t = |k: &str| j.text(k);
    let stream = build_stream(&json!({ "address": add, "network": first(&[j.s("net"), "tcp"]), "security": first(&[j.s("tls"), "none"]), "sni": t("sni"), "fp": t("fp"), "alpn": t("alpn"), "path": t("path"), "host": t("host"),
        "serviceName": if grpc { t("path") } else { String::new() }, "mode": if grpc { if j.s("type") == "multi" { "multi".into() } else { String::new() } } else { t("mode") }, "headerType": if grpc { String::new() } else { t("type") },
        "allowInsecure": j.at("allowInsecure") == &Value::Bool(true) || j.s("allowInsecure") == "1", "pcs": first(&[j.s("pcs"), j.s("pinSHA256")]), "vcn": t("vcn") }));
    let ob = json!({ "protocol": "vmess", "settings": { "vnext": [{ "address": add, "port": port, "users": [{ "id": t("id"), "alterId": int(&t("aid")).unwrap_or(0), "security": first(&[j.s("scy"), "auto"]) }] }] }, "streamSettings": stream });
    Ok(profile(t("ps"), "vmess", &add, port, ob))
}
fn parse_vless(link: &str) -> Res<Value> {
    let u = parse_url(link)?; let p = &u.params;
    let ob = json!({ "protocol": "vless", "settings": { "vnext": [{ "address": u.host, "port": u.port, "users": [clean(json!({ "id": u.user, "encryption": first(&[p.s("encryption"), "none"]), "flow": p.s("flow") }))] }] }, "streamSettings": stream_from_params(p, &u.host) });
    Ok(profile(u.name, "vless", &u.host, u.port.into(), ob))
}
fn parse_trojan(link: &str) -> Res<Value> {
    let mut u = parse_url(link)?; if !u.params.has("security") { u.params.put("security", "tls"); }
    let ob = json!({ "protocol": "trojan", "settings": { "servers": [{ "address": u.host, "port": u.port, "password": u.user }] }, "streamSettings": stream_from_params(&u.params, &u.host) });
    Ok(profile(u.name, "trojan", &u.host, u.port.into(), ob))
}
fn host_port(s: &str) -> Option<(String, i64)> {
    let (h, p) = s.rsplit_once(':')?; if p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit()) { return None; }
    let bare = h.trim_start_matches('[').trim_end_matches(']'); if bare.is_empty() || bare.contains(':') && !h.starts_with('[') { return None; } Some((bare.to_string(), p.parse().ok()?))
}
fn parse_ss(link: &str) -> Res<Value> {
    let bad = || "Invalid ss link".to_string(); let rest = &link["ss://".len()..]; let (rest, name) = match rest.split_once('#') { Some((r, n)) => (r, decode_or(n)), None => (rest, String::new()) };
    let (rest, q) = rest.split_once('?').unwrap_or((rest, "")); let q = query(q, |k| k); let rest = rest.strip_suffix('/').unwrap_or(rest);
    if q.b("plugin") { return Err("Shadowsocks plugins are not supported".into()); } let outline = q.has("outline") || q.has("prefix");
    let (method, password, host, port) = if let Some((user, hp)) = rest.rsplit_once('@') {
        let mut user = decode_or(user); if !user.contains(':') { user = b64decode(&user).ok_or_else(bad)?; }
        let (m, p) = user.split_once(':').ok_or_else(bad)?; let (h, port) = host_port(hp).ok_or_else(bad)?; (m.to_string(), p.to_string(), h, port)
    } else {
        let dec = b64decode(rest).ok_or_else(bad)?; let (user, hp) = dec.rsplit_once('@').ok_or_else(bad)?; let (m, p) = user.split_once(':').ok_or_else(bad)?; let (h, port) = host_port(hp).ok_or_else(bad)?; (m.to_string(), p.to_string(), h, port)
    };
    let mut p = profile(if name.is_empty() && outline { format!("Outline {host}") } else { name }, "shadowsocks", &host, port.into(), json!({ "protocol": "shadowsocks", "settings": { "servers": [{ "address": host, "port": port, "method": method, "password": password }] } }));
    p.put("kind", if outline { "outline" } else { "ss" }); Ok(p)
}
/// Outline's dynamic key, SIP008: { server, server_port, password, method }
fn ss_from_json(o: &Value, kind: &str) -> Option<Value> {
    if !o.b("server") || !o.b("server_port") || !o.b("method") { return None; } let port = opt(int(&o.text("server_port"))); let server = o.text("server");
    let name = first(&[o.s("remarks"), o.s("name"), &format!("{} {server}", if kind == "outline" { "Outline" } else { "SS" })]);
    let mut p = profile(name, "shadowsocks", &server, port.clone(), json!({ "protocol": "shadowsocks", "settings": { "servers": [{ "address": server, "port": port, "method": o.text("method"), "password": o.text("password") }] } })); p.put("kind", kind); Some(p)
}
fn from_json(cfg: Value) -> Res<Vec<Value>> {
    let all = match cfg { Value::Array(a) => a, x => vec![x] }; let mut out = vec![];
    for c in &all {
        if !c.is_object() { continue; }
        if let Some(p) = ss_from_json(c, if c.b("server_port") && !c.b("version") { "outline" } else { "ss" }) { out.push(p); continue; }
        if c.at("servers").is_array() && !c.b("protocol") { out.extend(c.a("servers").iter().filter_map(|s| ss_from_json(s, "ss"))); continue; }
        let ob = if c.at("outbounds").is_array() { c.a("outbounds").iter().find(|o| o.b("protocol") && !["freedom", "blackhole", "dns", "loopback"].contains(&o.s("protocol"))) } else if c.b("protocol") && c.b("settings") { Some(c) } else { None };
        let Some(ob) = ob else { continue }; let mut ob = ob.clone(); ob.del("tag"); ob.del("proxySettings"); let (address, port) = endpoint(&ob); let proto = ob.s("protocol").to_string();
        let name = first(&[c.s("remarks"), c.s("ps"), &if address.is_empty() { proto.clone() } else { format!("{address}:{}", say(&port)) }]);
        out.push(json!({ "name": name, "protocol": if proto == "hysteria" { "hysteria2" } else { &proto }, "address": address, "port": port, "outbound": ob }));
    }
    if out.is_empty() { Err("No usable outbound found in JSON".into()) } else { Ok(out) }
}

// ---------- Hysteria 2 (in Xray: protocol "hysteria", obfuscation and port hopping in "finalmask") ----------
fn mbps(v: &str) -> String { let n: f64 = v.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect::<String>().parse().unwrap_or(0.0); if n > 0.0 { format!("{n} mbps") } else { String::new() } }
fn parse_hysteria2(link: &str) -> Res<Value> {
    let (user, host, ports, q, name) = split_url(link, true).ok_or("Invalid Hysteria2 link")?; let p = query(&q, |k| k.to_lowercase()); let ports = if ports.is_empty() { "443".to_string() } else { ports };
    let port = int(&ports).filter(|x| *x > 0).unwrap_or(443); let mut hop = first(&[p.s("mport"), p.s("ports")]); if hop.is_empty() && ports.contains([',', '-']) { hop = ports.clone(); }
    let auth = decode_or(&first(&[user.as_deref().unwrap_or(""), p.s("auth")])); let sni = first(&[p.s("sni"), p.s("peer")]); let insecure = matches!(p.s("insecure"), "1" | "true") || p.s("allowinsecure") == "1";
    let numeric = host.contains(':') || host.chars().all(|c| c.is_ascii_digit() || c == '.'); let alpn = if p.s("alpn").is_empty() { vec!["h3".to_string()] } else { list(p.s("alpn")) };
    let tls = clean(json!({ "serverName": first(&[&sni, if numeric { "" } else { &host }]), "alpn": alpn, "allowInsecure": if insecure { Value::Bool(true) } else { Value::Null }, "pinnedPeerCertSha256": first(&[p.s("pinsha256"), p.s("pinnedpeercertsha256")]) }));
    let mut mask = json!({}); let pw = first(&[p.s("obfs-password"), p.s("obfspassword"), p.s("obfs_password")]); if p.s("obfs").eq_ignore_ascii_case("salamander") && !pw.is_empty() { mask.put("udp", json!([{ "type": "salamander", "settings": { "password": pw } }])); }
    let (up, down) = (mbps(&first(&[p.s("upmbps"), p.s("up")])), mbps(&first(&[p.s("downmbps"), p.s("down")]))); let mut quic = json!({ "congestion": if up.is_empty() && down.is_empty() { "bbr" } else { "brutal" } });
    if !up.is_empty() { quic.put("brutalUp", up); } if !down.is_empty() { quic.put("brutalDown", down); }
    if !hop.is_empty() { quic.put("udpHop", json!({ "ports": hop.split_whitespace().collect::<String>(), "interval": int(&first(&[p.s("hopinterval"), p.s("hop-interval")])).filter(|x| *x != 0).unwrap_or(30).max(5) })); }
    mask.put("quicParams", quic);
    let ob = json!({ "protocol": "hysteria", "settings": { "version": 2, "address": host, "port": port }, "streamSettings": { "network": "hysteria", "security": "tls", "tlsSettings": tls, "hysteriaSettings": { "version": 2, "auth": auth }, "finalmask": mask } });
    Ok(profile(name, "hysteria2", &host, port.into(), ob))
}

// ---------- WireGuard ----------
fn parse_wireguard(link: &str) -> Res<Value> {
    let (user, host, port, q, name) = split_url(link, false).filter(|x| x.0.is_some() && !x.2.is_empty()).ok_or("Invalid WireGuard link")?; let p = query(&q, |k| k.to_lowercase().replace(['_', '-'], ""));
    wireguard(json!({ "secretKey": first(&[&decode_or(&user.unwrap()), p.s("privatekey"), p.s("secretkey")]), "host": host, "port": int(&port), "publicKey": first(&[p.s("publickey"), p.s("peerpublickey"), p.s("pbk")]), "preSharedKey": first(&[p.s("presharedkey"), p.s("psk")]),
        "address": first(&[p.s("address"), p.s("ip"), p.s("localaddress")]), "reserved": p.s("reserved"), "mtu": p.s("mtu"), "keepAlive": first(&[p.s("keepalive"), p.s("persistentkeepalive")]), "allowedIPs": p.s("allowedips"), "dns": p.s("dns"), "name": name }))
}
/// a WireGuard .conf file ([Interface] / [Peer])
fn parse_wg_conf(t: &str) -> Res<Value> {
    let mut sec = json!({ "interface": {}, "peer": {} }); let mut cur = String::new();
    for raw in t.lines() {
        let line = raw.split(['#', ';']).next().unwrap().trim(); if line.is_empty() { continue; }
        if let Some(h) = line.strip_prefix('[').and_then(|x| x.strip_suffix(']')) { cur = h.to_lowercase(); if cur != "interface" && cur != "peer" { cur.clear(); } continue; }
        if let Some((k, v)) = line.split_once('=') { if !cur.is_empty() { let at = format!("{cur}.{}", k.trim().to_lowercase()); if !sec.has(&at) { sec.put(&at, v.trim()); } } }
    }
    let (i, p) = (sec.at("interface"), sec.at("peer")); if !i.b("privatekey") || !p.b("publickey") || !p.b("endpoint") { return Err("WireGuard config needs PrivateKey, PublicKey and Endpoint".into()); }
    let (host, port) = host_port(p.s("endpoint")).ok_or("Invalid WireGuard Endpoint")?;
    wireguard(json!({ "secretKey": i.s("privatekey"), "host": host, "port": port, "publicKey": p.s("publickey"), "preSharedKey": p.s("presharedkey"), "address": i.s("address"), "mtu": i.s("mtu"), "keepAlive": p.s("persistentkeepalive"),
        "allowedIPs": p.s("allowedips"), "reserved": first(&[i.s("reserved"), p.s("reserved")]), "dns": i.s("dns"), "name": "" }))
}
fn wireguard(o: Value) -> Res<Value> {
    if !o.b("secretKey") || !o.b("publicKey") { return Err("WireGuard needs a private key and the server public key".into()); }
    let address: Vec<String> = list(&first(&[o.s("address"), "10.0.0.2/32"])).into_iter().map(|a| if a.contains('/') { a } else if a.contains(':') { a + "/128" } else { a + "/32" }).collect();
    let r: Vec<&str> = o.s("reserved").split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()).collect(); let nums: Vec<u8> = r.iter().filter_map(|x| x.parse().ok()).collect();
    let reserved = if r.len() == 3 && nums.len() == 3 { json!(nums) } else if r.len() == 1 { b64bytes(r[0]).filter(|b| b.len() == 3).map(|b| json!(b)).unwrap_or(Value::Null) } else { Value::Null };
    let dns: Vec<String> = list(o.s("dns")).into_iter().filter(|x| x.contains(':') || x.chars().all(|c| c.is_ascii_digit() || c == '.')).collect(); let host = o.s("host"); let port = o.i("port");
    let peer = clean(json!({ "publicKey": o.s("publicKey"), "preSharedKey": o.s("preSharedKey"), "endpoint": if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }, "keepAlive": opt(int(o.s("keepAlive")).filter(|x| *x > 0)), "allowedIPs": list(o.s("allowedIPs")) }));
    let ob = json!({ "protocol": "wireguard", "settings": clean(json!({ "secretKey": o.s("secretKey"), "address": address, "peers": [peer], "mtu": int(o.s("mtu")).filter(|x| *x > 0).unwrap_or(1280), "reserved": reserved, "remoteDNS": dns })) });
    Ok(profile(first(&[o.s("name"), &format!("WireGuard {host}")]), "wireguard", host, port.into(), ob))
}

/// address and port shown in the list, for any outbound
pub fn endpoint(ob: &Value) -> (String, Value) {
    if ob.s("protocol") == "wireguard" { let ep = ob.s("settings.peers.0.endpoint"); return match host_port(ep) { Some((h, p)) => (h, p.into()), None => (ep.to_string(), "".into()) }; }
    let s = server_of(ob); (s.s("address").to_string(), if s.b("port") { s.at("port").clone() } else { "".into() })
}
/// where an outbound keeps its server
pub fn server_of(ob: &Value) -> &Value { let s = ob.at("settings"); if s.at("vnext.0").is_object() { s.at("vnext.0") } else if s.at("servers.0").is_object() { s.at("servers.0") } else { s } }
pub fn server_mut(ob: &mut Value) -> &mut Value { let at = if ob.at("settings.vnext.0").is_object() { "settings.vnext.0" } else if ob.at("settings.servers.0").is_object() { "settings.servers.0" } else { "settings" }; ob.slot(at) }

pub fn parse_link(line: &str) -> Res<Value> {
    let l = line.trim(); let scheme = l.split_once("://").map(|x| x.0.to_lowercase()).unwrap_or_default();
    match scheme.as_str() {
        "vmess" => parse_vmess(l), "vless" => parse_vless(l), "trojan" => parse_trojan(l), "ss" => parse_ss(l), "hysteria2" | "hy2" => parse_hysteria2(l), "wireguard" | "wg" => parse_wireguard(l),
        "tuic" | "hysteria" => Err(format!("{scheme} is not supported by Xray")), _ => Err("Unknown link type".into()),
    }
}
fn is_wg_conf(t: &str) -> bool { t.lines().any(|l| l.trim().eq_ignore_ascii_case("[interface]")) }
/// One or many links, a base64 subscription, a WireGuard file, or a JSON config → (servers, what could not be read)
pub fn parse_input(input: &str) -> (Vec<Value>, Vec<String>) {
    let mut t = input.trim_start_matches('\u{feff}').trim().to_string(); if t.is_empty() { return (vec![], vec!["Input is empty".into()]); }
    if t.starts_with(['{', '[']) {
        match serde_json::from_str::<Value>(&t).map_err(|e| format!("Not a valid JSON config: {e}")).and_then(from_json) { Ok(p) => return (p, vec![]), Err(e) => if !is_wg_conf(&t) { return (vec![], vec![e]); } }
    }
    if is_wg_conf(&t) { return match parse_wg_conf(&t) { Ok(p) => (vec![p], vec![]), Err(e) => (vec![], vec![e]) }; }
    if !t.contains("://") {
        match b64decode(&t) { Some(d) => t = d.trim().to_string(), None => return (vec![], vec!["Unrecognized input".into()]) }
        if t.starts_with(['{', '[']) { return parse_input(&t); }
    }
    let (mut ok, mut bad) = (vec![], vec![]);
    for line in t.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') { continue; }
        match parse_link(line) { Ok(mut p) => { p.put("link", line); ok.push(p); } Err(e) => bad.push(format!("{e}: {}…", line.chars().take(40).collect::<String>())) }
    }
    (ok, bad)
}

// ---------- editable fields <-> outbound ----------
pub fn fields(ob: &Value) -> Value {
    let s = if ob.at("settings.vnext.0").is_object() || ob.at("settings.servers.0").is_object() { server_of(ob) } else { &Value::Null }; let u = s.at("users.0"); let st = ob.at("streamSettings"); let net = first(&[st.s("network"), "tcp"]);
    let (tls, rl, ws, grpc, hu, xh, h2, kcp) = (st.at("tlsSettings"), st.at("realitySettings"), st.at("wsSettings"), st.at("grpcSettings"), st.at("httpupgradeSettings"), st.at("xhttpSettings"), st.at("httpSettings"), st.at("kcpSettings"));
    let th = st.at("tcpSettings.header"); let rq = th.at("request"); let join = |v: &[Value]| strings(v).join(",");
    json!({
        "protocol": ob.s("protocol"), "address": s.s("address"), "port": s.text("port"), "id": u.s("id"), "flow": u.s("flow"), "encryption": first(&[u.s("encryption"), "none"]), "alterId": u.i("alterId"), "vmessSecurity": first(&[u.s("security"), "auto"]),
        "password": s.s("password"), "method": first(&[s.s("method"), "chacha20-ietf-poly1305"]), "network": if net == "raw" { "tcp" } else { &net }, "security": first(&[st.s("security"), "none"]), "sni": first(&[tls.s("serverName"), rl.s("serverName")]),
        "fp": first(&[tls.s("fingerprint"), rl.s("fingerprint")]), "alpn": join(tls.a("alpn")), "allowInsecure": tls.b("allowInsecure"), "pcs": tls.s("pinnedPeerCertSha256"), "vcn": tls.s("verifyPeerCertByName"), "pbk": rl.s("publicKey"), "sid": rl.s("shortId"), "spx": rl.s("spiderX"),
        "path": first(&[ws.s("path"), hu.s("path"), xh.s("path"), h2.s("path"), rq.s("path.0")]), "host": first(&[ws.s("host"), ws.s("headers.Host"), hu.s("host"), xh.s("host"), &join(h2.a("host")), &join(rq.a("headers.Host"))]), "serviceName": grpc.s("serviceName"),
        "mode": if net == "grpc" { if grpc.b("multiMode") { "multi".into() } else { "gun".to_string() } } else { first(&[xh.s("mode"), "auto"]) }, "headerType": first(&[th.s("type"), kcp.s("header.type"), "none"]), "seed": kcp.s("seed"),
    })
}
pub fn from_fields(f: &Value, base: &Value) -> Value {
    let port = opt(int(&f.text("port"))); let add = f.s("address");
    let mut ob = match f.s("protocol") {
        "vless" => json!({ "protocol": "vless", "settings": { "vnext": [{ "address": add, "port": port, "users": [clean(json!({ "id": f.s("id"), "encryption": first(&[f.s("encryption"), "none"]), "flow": f.s("flow") }))] }] } }),
        "vmess" => json!({ "protocol": "vmess", "settings": { "vnext": [{ "address": add, "port": port, "users": [{ "id": f.s("id"), "alterId": f.i("alterId"), "security": first(&[f.s("vmessSecurity"), "auto"]) }] }] } }),
        "trojan" => json!({ "protocol": "trojan", "settings": { "servers": [{ "address": add, "port": port, "password": f.s("password") }] } }),
        "shadowsocks" => return json!({ "protocol": "shadowsocks", "settings": { "servers": [{ "address": add, "port": port, "method": f.s("method"), "password": f.s("password") }] } }),
        _ => return base.clone(), // a protocol without a form stays as it is
    };
    let mut o = f.clone(); if f.s("network") == "grpc" && f.s("mode") != "multi" { o.put("mode", ""); } if !f.has("vcn") { o.put("vcn", base.s("streamSettings.tlsSettings.verifyPeerCertByName")); } ob.put("streamSettings", build_stream(&o)); ob
}

pub fn to_link(p: &Value) -> String {
    if p.b("dynamicUrl") && p.b("link") { return p.s("link").into(); } let ob = p.at("outbound"); let name = encode(p.s("name")); let wrap = |h: &str| if h.contains(':') { format!("[{h}]") } else { h.to_string() };
    let mut q: Vec<(&str, String)> = vec![]; macro_rules! set { ($k:expr, $v:expr) => {{ let v: String = $v.to_string(); if !v.is_empty() { q.push(($k, v)); } }}; }
    if ob.s("protocol") == "hysteria" {
        let st = ob.at("streamSettings"); let t = st.at("tlsSettings"); let m = st.at("finalmask"); let qp = m.at("quicParams"); let leading = |s: &str| s.split(' ').next().unwrap_or("").to_string();
        set!("sni", t.s("serverName")); if t.b("allowInsecure") { set!("insecure", "1"); } set!("pinSHA256", t.s("pinnedPeerCertSha256"));
        if let Some(x) = m.a("udp").iter().find(|x| x.s("type") == "salamander") { set!("obfs", "salamander"); set!("obfs-password", x.s("settings.password")); }
        set!("mport", qp.s("udpHop.ports")); set!("upmbps", leading(qp.s("brutalUp"))); set!("downmbps", leading(qp.s("brutalDown")));
        return format!("hysteria2://{}@{}:{}/?{}#{name}", encode(st.s("hysteriaSettings.auth")), wrap(ob.s("settings.address")), ob.text("settings.port"), form(&q));
    }
    if ob.s("protocol") == "wireguard" {
        let s = ob.at("settings"); let pe = s.at("peers.0"); let join = |v: &[Value]| v.iter().map(say).collect::<Vec<_>>().join(",");
        q.push(("publickey", pe.s("publicKey").into())); set!("presharedkey", pe.s("preSharedKey")); q.push(("address", join(s.a("address")))); set!("reserved", join(s.a("reserved"))); set!("mtu", s.text("mtu")); set!("keepalive", pe.text("keepAlive")); set!("allowedips", join(pe.a("allowedIPs"))); set!("dns", join(s.a("remoteDNS")));
        return format!("wireguard://{}@{}/?{}#{name}", encode(s.s("secretKey")), pe.s("endpoint"), form(&q));
    }
    let f = fields(ob); let host = wrap(f.s("address")); let port = f.s("port"); let net = f.s("network");
    match f.s("protocol") {
        "shadowsocks" => return format!("ss://{}@{host}:{port}#{name}", b64encode(format!("{}:{}", f.s("method"), f.s("password")).as_bytes()).trim_end_matches('=')),
        "vmess" => {
            let grpc = net == "grpc"; let mut j = json!({ "v": "2", "ps": p.s("name"), "add": f.s("address"), "port": port, "id": f.s("id"), "aid": f.text("alterId"), "scy": f.s("vmessSecurity"), "net": net, "type": if grpc { f.s("mode") } else { f.s("headerType") }, "host": f.s("host"),
                "path": if grpc { f.s("serviceName") } else { f.s("path") }, "tls": if f.s("security") == "none" { "" } else { f.s("security") }, "sni": f.s("sni"), "alpn": f.s("alpn"), "fp": f.s("fp") });
            if f.b("pcs") { j.put("pcs", f.s("pcs")); } if f.b("vcn") { j.put("vcn", f.s("vcn")); } return format!("vmess://{}", b64encode(j.to_string().as_bytes()));
        }
        "vless" | "trojan" => {} _ => return p.s("link").into(),
    }
    let vless = f.s("protocol") == "vless"; let sec = f.s("security"); if vless { set!("encryption", f.s("encryption")); set!("flow", f.s("flow")); }
    set!("security", sec); set!("sni", f.s("sni")); set!("fp", f.s("fp")); set!("alpn", f.s("alpn")); if sec == "reality" { set!("pbk", f.s("pbk")); set!("sid", f.s("sid")); set!("spx", f.s("spx")); }
    if f.b("allowInsecure") { set!("allowInsecure", "1"); } if sec == "tls" { set!("pcs", f.s("pcs")); set!("vcn", f.s("vcn")); } set!("type", net); let head = f.s("headerType");
    if ["ws", "httpupgrade", "xhttp", "http"].contains(&net) || net == "tcp" && head == "http" { set!("path", f.s("path")); set!("host", f.s("host")); }
    if net == "tcp" && head == "http" { set!("headerType", "http"); } if net == "kcp" { if head != "none" { set!("headerType", head); } set!("seed", f.s("seed")); }
    if net == "grpc" { q.push(("serviceName", f.s("serviceName").into())); if f.s("mode") == "multi" { set!("mode", "multi"); } } if net == "xhttp" { set!("mode", f.s("mode")); }
    format!("{}://{}@{host}:{port}?{}#{name}", f.s("protocol"), if vless { f.s("id").to_string() } else { encode(f.s("password")) }, form(&q))
}

/// ssconf://host/path → https://host/path (an Outline key that can change)
pub fn ssconf(link: &str) -> Option<(String, String)> {
    let l = link.trim(); if !l.get(..9)?.eq_ignore_ascii_case("ssconf://") { return None; } let (u, n) = l[9..].split_once('#').unwrap_or((&l[9..], "")); if u.is_empty() { return None; } Some((format!("https://{u}"), decode_or(n)))
}
/// what such an address answers: JSON, or a ss:// line
pub fn outline_dynamic(body: &str, name: &str) -> Res<Value> {
    let t = body.trim(); let mut p = if t.starts_with('{') {
        let j: Value = serde_json::from_str(t).map_err(|_| "Unreadable Outline key response")?; if j.b("error") { return Err(first(&[j.s("error.message"), "Outline server returned an error"])); } ss_from_json(&j, "outline")
    } else if t.get(..5).map_or(false, |x| x.eq_ignore_ascii_case("ss://")) { let mut p = parse_ss(t.split_whitespace().next().unwrap())?; p.put("kind", "outline"); Some(p) } else { None }.ok_or("Unreadable Outline key response")?;
    if !name.is_empty() { p.put("name", name); } Ok(p)
}
