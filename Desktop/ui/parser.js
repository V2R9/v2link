// Parses v2ray share links / subscriptions / JSON configs into Xray outbounds.
(function (root) {
  'use strict';

  function b64decode(s) {
    s = String(s).trim().replace(/\s+/g, '').replace(/-/g, '+').replace(/_/g, '/');
    while (s.length % 4) s += '=';
    const bin = atob(s);
    const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
    return new TextDecoder().decode(bytes);
  }

  function safeDecode(s) {
    try { return decodeURIComponent(s); } catch (e) { return s; }
  }

  // Remove undefined / empty-string keys
  function clean(o) {
    const r = {};
    for (const k in o) {
      const v = o[k];
      if (v === undefined || v === null || v === '') continue;
      if (Array.isArray(v) && v.length === 0) continue;
      r[k] = v;
    }
    return r;
  }

  function splitList(s) {
    return s ? String(s).split(',').map((x) => x.trim()).filter(Boolean) : [];
  }

  // scheme://userinfo@host:port/?query#name
  function parseUrl(link) {
    const m = link.match(/^([a-z0-9]+):\/\/([^@]*)@(\[[^\]]+\]|[^:\/?#]+):(\d+)\/?(\?[^#]*)?(#.*)?$/i);
    if (!m) throw new Error('Invalid link format');
    const params = {};
    new URLSearchParams(m[5] || '').forEach((v, k) => { params[k] = v; });
    return {
      scheme: m[1].toLowerCase(),
      user: safeDecode(m[2]),
      host: m[3].replace(/^\[|\]$/g, ''),
      port: parseInt(m[4], 10),
      params,
      name: m[6] ? safeDecode(m[6].slice(1)) : '',
    };
  }

  function buildStream(o) {
    let net = (o.network || 'tcp').toLowerCase();
    if (net === 'raw') net = 'tcp';
    if (net === 'h2') net = 'http';
    if (net === 'splithttp') net = 'xhttp';
    let security = (o.security || 'none').toLowerCase();
    if (security === 'xtls') security = 'tls';
    if (security === '' || security === '0') security = 'none';

    const ss = { network: net, security };
    const alpn = splitList(o.alpn);
    const firstHost = splitList(o.host)[0];

    if (security === 'tls') {
      ss.tlsSettings = clean({
        serverName: o.sni || firstHost || o.address,
        fingerprint: o.fp,
        alpn,
        allowInsecure: o.allowInsecure ? true : undefined,
        pinnedPeerCertSha256: o.pcs || undefined,
        verifyPeerCertByName: o.vcn || undefined,
      });
    } else if (security === 'reality') {
      ss.realitySettings = clean({
        serverName: o.sni || firstHost,
        fingerprint: o.fp || 'chrome',
        publicKey: o.pbk,
        shortId: o.sid,
        spiderX: o.spx,
      });
    }

    switch (net) {
      case 'tcp':
        if (o.headerType === 'http') {
          ss.tcpSettings = {
            header: {
              type: 'http',
              request: { path: [o.path || '/'], headers: clean({ Host: splitList(o.host) }) },
            },
          };
        }
        break;
      case 'ws':
        ss.wsSettings = clean({ path: o.path || '/', host: firstHost });
        break;
      case 'grpc':
        ss.grpcSettings = clean({
          serviceName: o.serviceName || o.path || '',
          multiMode: o.mode === 'multi' ? true : undefined,
          authority: o.authority,
        });
        break;
      case 'http':
        ss.httpSettings = clean({ path: o.path || '/', host: splitList(o.host) });
        break;
      case 'httpupgrade':
        ss.httpupgradeSettings = clean({ path: o.path || '/', host: firstHost });
        break;
      case 'xhttp': {
        let extra;
        if (o.extra) { try { extra = typeof o.extra === 'string' ? JSON.parse(o.extra) : o.extra; } catch (e) { /* ignore */ } }
        ss.xhttpSettings = clean({ path: o.path || '/', host: firstHost, mode: o.mode || 'auto', extra });
        break;
      }
      case 'kcp':
      case 'mkcp':
        ss.network = 'kcp';
        ss.kcpSettings = clean({ header: { type: o.headerType || 'none' }, seed: o.seed });
        break;
      default:
        break;
    }
    return ss;
  }

  function streamFromParams(p, address) {
    return buildStream({
      address,
      network: p.type || p.net || 'tcp',
      security: p.security,
      sni: p.sni || p.peer,
      fp: p.fp,
      alpn: p.alpn,
      pbk: p.pbk,
      sid: p.sid,
      spx: p.spx,
      path: p.path,
      host: p.host,
      serviceName: p.serviceName,
      authority: p.authority,
      mode: p.mode,
      headerType: p.headerType,
      seed: p.seed,
      extra: p.extra,
      allowInsecure: p.allowInsecure === '1' || p.allowInsecure === 'true' || p.insecure === '1',
      pcs: p.pcs || p.pinSHA256 || p.pinsha256 || p.pinnedPeerCertSha256,
      vcn: p.vcn || p.verifyPeerCertByName,
    });
  }

  function parseVmess(link) {
    const body = link.slice('vmess://'.length).split('#')[0];
    let j;
    try { j = JSON.parse(b64decode(body)); } catch (e) { throw new Error('Unreadable vmess link'); }
    const address = j.add;
    const port = parseInt(j.port, 10);
    const outbound = {
      protocol: 'vmess',
      settings: {
        vnext: [{ address, port, users: [{ id: j.id, alterId: parseInt(j.aid || 0, 10), security: j.scy || 'auto' }] }],
      },
      streamSettings: buildStream({
        address,
        network: j.net || 'tcp',
        security: j.tls || 'none',
        sni: j.sni,
        fp: j.fp,
        alpn: j.alpn,
        path: j.path,
        host: j.host,
        serviceName: j.net === 'grpc' ? j.path : undefined,
        mode: j.net === 'grpc' ? (j.type === 'multi' ? 'multi' : undefined) : j.mode,
        headerType: j.net === 'grpc' ? undefined : j.type,
        allowInsecure: j.allowInsecure === true || j.allowInsecure === '1',
        pcs: j.pcs || j.pinSHA256,
        vcn: j.vcn,
      }),
    };
    return { name: j.ps || `${address}:${port}`, protocol: 'vmess', address, port, outbound };
  }

  function parseVless(link) {
    const u = parseUrl(link);
    const p = u.params;
    const outbound = {
      protocol: 'vless',
      settings: {
        vnext: [{
          address: u.host,
          port: u.port,
          users: [clean({ id: u.user, encryption: p.encryption || 'none', flow: p.flow })],
        }],
      },
      streamSettings: streamFromParams(p, u.host),
    };
    return { name: u.name || `${u.host}:${u.port}`, protocol: 'vless', address: u.host, port: u.port, outbound };
  }

  function parseTrojan(link) {
    const u = parseUrl(link);
    const p = Object.assign({ security: 'tls' }, u.params);
    const outbound = {
      protocol: 'trojan',
      settings: { servers: [{ address: u.host, port: u.port, password: u.user }] },
      streamSettings: streamFromParams(p, u.host),
    };
    return { name: u.name || `${u.host}:${u.port}`, protocol: 'trojan', address: u.host, port: u.port, outbound };
  }

  function parseShadowsocks(link) {
    let rest = link.slice('ss://'.length);
    let name = '';
    const hashAt = rest.indexOf('#');
    if (hashAt >= 0) { name = safeDecode(rest.slice(hashAt + 1)); rest = rest.slice(0, hashAt); }
    const q = new URLSearchParams(rest.includes('?') ? rest.slice(rest.indexOf('?') + 1) : '');
    rest = rest.split('?')[0].replace(/\/$/, '');
    if (q.get('plugin')) throw new Error('Shadowsocks plugins are not supported');
    const isOutline = q.has('outline') || q.has('prefix');
    let method, password, host, port;
    if (rest.includes('@')) {
      const at = rest.lastIndexOf('@');
      let userinfo = safeDecode(rest.slice(0, at));
      const hp = rest.slice(at + 1);
      if (!userinfo.includes(':')) userinfo = b64decode(userinfo);
      const c = userinfo.indexOf(':');
      method = userinfo.slice(0, c); password = userinfo.slice(c + 1);
      const m = hp.match(/^(\[[^\]]+\]|[^:]+):(\d+)$/);
      if (!m) throw new Error('Invalid ss link');
      host = m[1].replace(/^\[|\]$/g, ''); port = parseInt(m[2], 10);
    } else {
      const dec = b64decode(rest);
      const m = dec.match(/^([^:]+):(.*)@(\[[^\]]+\]|[^:@]+):(\d+)$/);
      if (!m) throw new Error('Invalid ss link');
      method = m[1]; password = m[2]; host = m[3].replace(/^\[|\]$/g, ''); port = parseInt(m[4], 10);
    }
    const outbound = {
      protocol: 'shadowsocks',
      settings: { servers: [{ address: host, port, method, password }] },
    };
    return {
      name: name || (isOutline ? `Outline ${host}` : `${host}:${port}`),
      protocol: 'shadowsocks', kind: isOutline ? 'outline' : 'ss',
      address: host, port, outbound,
    };
  }

  // Outline dynamic key JSON / SIP008: {server, server_port, password, method}
  function ssFromJson(o, kind) {
    if (!o || !o.server || !o.server_port || !o.method) return null;
    const port = parseInt(o.server_port, 10);
    return {
      name: o.remarks || o.name || `${kind === 'outline' ? 'Outline' : 'SS'} ${o.server}`,
      protocol: 'shadowsocks', kind,
      address: o.server, port,
      outbound: { protocol: 'shadowsocks', settings: { servers: [{ address: o.server, port, method: o.method, password: o.password || '' }] } },
    };
  }

  const SKIP_PROTOCOLS = ['freedom', 'blackhole', 'dns', 'loopback'];

  function fromJsonConfig(cfg) {
    const list = Array.isArray(cfg) ? cfg : [cfg];
    const out = [];
    for (const c of list) {
      if (!c || typeof c !== 'object') continue;
      const direct = ssFromJson(c, c.server_port && !c.version ? 'outline' : 'ss');
      if (direct) { out.push(direct); continue; }
      if (Array.isArray(c.servers) && !c.protocol) {
        for (const s of c.servers) { const p = ssFromJson(s, 'ss'); if (p) out.push(p); }
        continue;
      }
      let ob;
      if (Array.isArray(c.outbounds)) {
        ob = c.outbounds.find((o) => o && o.protocol && !SKIP_PROTOCOLS.includes(o.protocol));
      } else if (c.protocol && c.settings) {
        ob = c; // a bare outbound object
      }
      if (!ob) continue;
      const copy = JSON.parse(JSON.stringify(ob));
      delete copy.tag;
      delete copy.proxySettings;
      const { address, port } = endpointOf(copy);
      out.push({
        name: c.remarks || c.ps || (address ? `${address}:${port}` : copy.protocol),
        protocol: copy.protocol === 'hysteria' ? 'hysteria2' : copy.protocol,
        address,
        port,
        outbound: copy,
      });
    }
    if (!out.length) throw new Error('No usable outbound found in JSON');
    return out;
  }

  // ---------- Hysteria 2 (Xray 26: protocol "hysteria", transport "hysteria", obfs/port hopping in finalmask) ----------
  // hysteria2://auth@host:443,20000-30000/?sni=x&insecure=1&obfs=salamander&obfs-password=y&mport=20000-30000&pinSHA256=..&upmbps=50&downmbps=200#name
  function parseHysteria2(link) {
    const m = link.trim().match(/^(?:hysteria2|hy2):\/\/(?:([^@]*)@)?(\[[^\]]+\]|[^:\/?#]+)(?::([\d,\-]+))?\/?(\?[^#]*)?(#.*)?$/i);
    if (!m) throw new Error('Invalid Hysteria2 link');
    const p = {};
    new URLSearchParams(m[4] || '').forEach((v, k) => { p[k.toLowerCase()] = v; });
    const host = m[2].replace(/^\[|\]$/g, '');
    const ports = (m[3] || '443').split(',');
    const port = parseInt(ports[0], 10) || 443;
    let hop = p.mport || p.ports || '';
    if (!hop && (ports.length > 1 || ports[0].includes('-'))) hop = m[3];
    const auth = safeDecode(m[1] || p.auth || '');
    const name = m[5] ? safeDecode(m[5].slice(1)) : `${host}:${port}`;
    return hysteriaProfile({
      host, port, auth, name, sni: p.sni || p.peer || '', insecure: p.insecure === '1' || p.insecure === 'true' || p.allowinsecure === '1',
      obfs: (p.obfs || '').toLowerCase(), obfsPassword: p['obfs-password'] || p.obfspassword || p.obfs_password || '',
      hop, hopInterval: parseInt(p.hopinterval || p['hop-interval'] || '', 10) || 30,
      pin: p.pinsha256 || p.pinnedpeercertsha256 || '', up: p.upmbps || p.up || '', down: p.downmbps || p.down || '',
      alpn: p.alpn || '',
    });
  }
  function mbps(v) { const n = parseFloat(String(v || '').replace(/[^\d.]/g, '')); return n > 0 ? `${n} mbps` : ''; }
  function hysteriaProfile(o) {
    const tls = clean({
      serverName: o.sni || (/^[\d.]+$|:/.test(o.host) ? undefined : o.host),
      alpn: o.alpn ? splitList(o.alpn) : ['h3'],
      allowInsecure: o.insecure ? true : undefined,
      pinnedPeerCertSha256: o.pin || undefined,
    });
    const finalmask = {};
    if (o.obfs === 'salamander' && o.obfsPassword) finalmask.udp = [{ type: 'salamander', settings: { password: o.obfsPassword } }];
    const up = mbps(o.up), down = mbps(o.down);
    const quic = {};
    if (up || down) Object.assign(quic, { congestion: 'brutal' }, up ? { brutalUp: up } : {}, down ? { brutalDown: down } : {});
    else quic.congestion = 'bbr';
    if (o.hop) quic.udpHop = { ports: String(o.hop).replace(/\s+/g, ''), interval: Math.max(5, o.hopInterval || 30) };
    finalmask.quicParams = quic;
    const outbound = {
      protocol: 'hysteria',
      settings: { version: 2, address: o.host, port: o.port },
      streamSettings: { network: 'hysteria', security: 'tls', tlsSettings: tls, hysteriaSettings: { version: 2, auth: o.auth }, finalmask },
    };
    return { name: o.name, protocol: 'hysteria2', address: o.host, port: o.port, outbound };
  }

  // ---------- WireGuard ----------
  // wireguard://PRIVATEKEY@host:port/?publickey=..&address=10.0.0.2/32,fd00::2/128&presharedkey=..&reserved=1,2,3&mtu=1280&keepalive=25#name
  function parseWireGuard(link) {
    const m = link.trim().match(/^(?:wireguard|wg):\/\/([^@]*)@(\[[^\]]+\]|[^:\/?#]+):(\d+)\/?(\?[^#]*)?(#.*)?$/i);
    if (!m) throw new Error('Invalid WireGuard link');
    const p = {};
    new URLSearchParams(m[4] || '').forEach((v, k) => { p[k.toLowerCase().replace(/[_-]/g, '')] = v; });
    const host = m[2].replace(/^\[|\]$/g, '');
    return wireguardProfile({
      secretKey: safeDecode(m[1]) || p.privatekey || p.secretkey, host, port: parseInt(m[3], 10),
      publicKey: p.publickey || p.peerpublickey || p.pbk, preSharedKey: p.presharedkey || p.psk,
      address: p.address || p.ip || p.localaddress, reserved: p.reserved, mtu: p.mtu, keepAlive: p.keepalive || p.persistentkeepalive,
      allowedIPs: p.allowedips, dns: p.dns, name: m[5] ? safeDecode(m[5].slice(1)) : '',
    });
  }
  // A standard WireGuard .conf file ([Interface] / [Peer])
  function parseWgConf(text) {
    const sec = { interface: {}, peer: {} };
    let cur = null;
    for (const raw of String(text).split(/\r?\n/)) {
      const line = raw.replace(/[#;].*$/, '').trim();
      if (!line) continue;
      const h = line.match(/^\[(\w+)\]$/);
      if (h) { cur = sec[h[1].toLowerCase()] ? h[1].toLowerCase() : null; continue; }
      const kv = line.match(/^([\w]+)\s*=\s*(.+)$/);
      if (cur && kv && !(kv[1].toLowerCase() in sec[cur])) sec[cur][kv[1].toLowerCase()] = kv[2].trim();
    }
    const I = sec.interface, P = sec.peer;
    if (!I.privatekey || !P.publickey || !P.endpoint) throw new Error('WireGuard config needs PrivateKey, PublicKey and Endpoint');
    const ep = P.endpoint.match(/^\[?([^\]]+?)\]?:(\d+)$/);
    if (!ep) throw new Error('Invalid WireGuard Endpoint');
    return wireguardProfile({
      secretKey: I.privatekey, host: ep[1], port: parseInt(ep[2], 10), publicKey: P.publickey, preSharedKey: P.presharedkey,
      address: I.address, mtu: I.mtu, keepAlive: P.persistentkeepalive, allowedIPs: P.allowedips, reserved: I.reserved || P.reserved,
      dns: I.dns, name: '',
    });
  }
  function wireguardProfile(o) {
    if (!o.secretKey || !o.publicKey) throw new Error('WireGuard needs a private key and the server public key');
    const isIp = (x) => /^[\d.]+$/.test(x) || x.includes(':');
    const address = splitList(o.address || '10.0.0.2/32').map((a) => (a.includes('/') ? a : a + (a.includes(':') ? '/128' : '/32')));
    let reserved;
    if (o.reserved) {
      const r = String(o.reserved).split(/[,\s]+/).filter(Boolean).map(Number);
      if (r.length === 3 && r.every((x) => x >= 0 && x <= 255)) reserved = r;
      else if (r.length === 1) { try { const b = atob(String(o.reserved)); if (b.length === 3) reserved = [...b].map((c) => c.charCodeAt(0)); } catch (e) { /* ignore */ } }
    }
    const dns = splitList(o.dns || '').filter(isIp);
    const outbound = {
      protocol: 'wireguard',
      settings: clean({
        secretKey: o.secretKey,
        address,
        peers: [clean({
          publicKey: o.publicKey, preSharedKey: o.preSharedKey || undefined,
          endpoint: `${o.host.includes(':') ? '[' + o.host + ']' : o.host}:${o.port}`,
          keepAlive: parseInt(o.keepAlive, 10) || undefined,
          allowedIPs: o.allowedIPs ? splitList(o.allowedIPs) : undefined,
        })],
        mtu: parseInt(o.mtu, 10) || 1280,
        reserved,
        remoteDNS: dns.length ? dns : undefined,
      }),
    };
    return { name: o.name || `WireGuard ${o.host}`, protocol: 'wireguard', address: o.host, port: o.port, outbound };
  }

  // address/port shown in the server list for any outbound
  function endpointOf(ob) {
    const s = (ob && ob.settings) || {};
    if (ob && ob.protocol === 'wireguard') {
      const ep = String((s.peers && s.peers[0] && s.peers[0].endpoint) || '');
      const m = ep.match(/^\[?([^\]]+?)\]?:(\d+)$/);
      return m ? { address: m[1], port: parseInt(m[2], 10) } : { address: ep, port: '' };
    }
    const srv = (s.vnext && s.vnext[0]) || (s.servers && s.servers[0]) || s;
    return { address: typeof srv.address === 'string' ? srv.address : '', port: srv.port || '' };
  }

  function parseLink(line) {
    const l = line.trim();
    const scheme = (l.match(/^([a-z0-9]+):\/\//i) || [])[1];
    switch ((scheme || '').toLowerCase()) {
      case 'vmess': return parseVmess(l);
      case 'vless': return parseVless(l);
      case 'trojan': return parseTrojan(l);
      case 'ss': return parseShadowsocks(l);
      case 'hysteria2': case 'hy2': return parseHysteria2(l);
      case 'wireguard': case 'wg': return parseWireGuard(l);
      case 'tuic': case 'hysteria':
        throw new Error(`${scheme} is not supported by Xray`);
      default:
        throw new Error('Unknown link type');
    }
  }

  // Accepts: one or many links, a base64 subscription, or an Xray/v2ray JSON config.
  // Returns { profiles: [...], errors: [...] }
  function parseInput(text) {
    let t = String(text || '').replace(/^﻿/, '').trim();
    if (!t) return { profiles: [], errors: ['Input is empty'] };

    if (t[0] === '{' || t[0] === '[') {
      try { return { profiles: fromJsonConfig(JSON.parse(t)), errors: [] }; }
      catch (e) {
        if (!/^\[interface\]/im.test(t)) return { profiles: [], errors: [e.message] };
      }
    }
    if (/^\s*\[interface\]/im.test(t)) {
      try { return { profiles: [parseWgConf(t)], errors: [] }; }
      catch (e) { return { profiles: [], errors: [e.message] }; }
    }

    if (!/:\/\//.test(t)) {
      try { t = b64decode(t).trim(); } catch (e) { return { profiles: [], errors: ['Unrecognized input'] }; }
      if (t[0] === '{' || t[0] === '[') return parseInput(t);
    }

    const profiles = [];
    const errors = [];
    for (const line of t.split(/\r?\n/)) {
      if (!line.trim() || line.trim().startsWith('#')) continue;
      try { const p = parseLink(line); p.link = line.trim(); profiles.push(p); }
      catch (e) { errors.push(`${e.message}: ${line.trim().slice(0, 40)}…`); }
    }
    return { profiles, errors };
  }

  // Full Xray config: local SOCKS inbound -> selected outbound (+ per-site server outbounds)
  // opts: { adblock, logLevel, mux: {concurrency}|null, fragment: {packets,length,interval}|null,
  //         extra: [{ tag, outbound, domains: [] }] }
  function prepareOutbound(ob, tag, opts) {
    const o = JSON.parse(JSON.stringify(ob));
    o.tag = tag;
    // with a certificate pin, "allowInsecure" is not needed (and Xray 26 refuses it)
    const tls = o.streamSettings && o.streamSettings.tlsSettings;
    if (tls && tls.allowInsecure && tls.pinnedPeerCertSha256) delete tls.allowInsecure;
    // Hysteria2 and WireGuard run over UDP: no TLS fragment or mux for them
    if (o.protocol === 'hysteria' || o.protocol === 'wireguard') return o;
    if (opts.fragment) {
      o.streamSettings = o.streamSettings || {};
      o.streamSettings.sockopt = Object.assign({}, o.streamSettings.sockopt, { dialerProxy: 'fragment' });
    }
    const flow = o.settings && o.settings.vnext && o.settings.vnext[0].users && o.settings.vnext[0].users[0].flow;
    const net = o.streamSettings && o.streamSettings.network;
    if (opts.mux && !flow && net !== 'xhttp') o.mux = { enabled: true, concurrency: Number(opts.mux.concurrency) || 8 };
    return o;
  }

  // opts.pool: [outbound, …] → "Auto · Best Server": Xray picks the fastest working one and switches when it fails
  function buildXrayConfig(outbound, socksPort, opts = {}) {
    const extra = opts.extra || [];
    const pool = opts.pool && opts.pool.length ? opts.pool : null;
    const outbounds = [];
    if (pool) {
      let firstErr = null;
      pool.forEach((ob, i) => { try { outbounds.push(prepareOutbound(ob, 'auto-' + i, opts)); } catch (e) { firstErr = firstErr || e; } });
      if (!outbounds.length) throw firstErr || new Error('No servers to choose from');
    } else outbounds.push(prepareOutbound(outbound, 'proxy', opts));
    for (const e of extra) outbounds.push(prepareOutbound(e.outbound, e.tag, opts));
    outbounds.push({ tag: 'direct', protocol: 'freedom' }, { tag: 'block', protocol: 'blackhole' });
    if (opts.fragment) {
      outbounds.push({
        tag: 'fragment', protocol: 'freedom',
        settings: { fragment: {
          packets: opts.fragment.packets || 'tlshello',
          length: opts.fragment.length || '100-200',
          interval: opts.fragment.interval || '10-20',
        } },
        streamSettings: { sockopt: { tcpNoDelay: true } },
      });
    }
    const rules = [];
    for (const e of extra) {
      if (e.domains && e.domains.length) rules.push({ type: 'field', domain: e.domains.map((d) => 'domain:' + d), outboundTag: e.tag });
    }
    // thousands of ad domains from geosite.dat (shipped with Xray)
    if (opts.adblock) rules.push({ type: 'field', domain: ['geosite:category-ads-all'], outboundTag: 'block' });
    rules.push({ type: 'field', ip: ['127.0.0.0/8', '10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '::1/128', 'fc00::/7'], outboundTag: 'direct' });
    if (pool) rules.push({ type: 'field', network: 'tcp,udp', balancerTag: 'best' });
    const auto = pool ? {
      balancers: [{ tag: 'best', selector: ['auto-'], strategy: { type: 'leastPing' }, fallbackTag: outbounds[0].tag }],
    } : {};
    return {
      log: { loglevel: opts.logLevel || 'warning' },
      inbounds: [{
        tag: 'socks-in', listen: '127.0.0.1', port: socksPort, protocol: 'socks',
        settings: { auth: 'noauth', udp: true },
        sniffing: { enabled: true, destOverride: ['http', 'tls', 'quic'], routeOnly: true },
      }],
      outbounds,
      routing: { domainStrategy: 'AsIs', rules, ...auto },
      ...(pool ? { observatory: { subjectSelector: ['auto-'], probeUrl: 'https://www.gstatic.com/generate_204', probeInterval: '1m', enableConcurrency: true } } : {}),
    };
  }

  // ---------- editable fields <-> outbound ----------
  function fieldsFromOutbound(ob) {
    const s = ob.settings || {};
    const srv = (s.vnext && s.vnext[0]) || (s.servers && s.servers[0]) || {};
    const user = (srv.users && srv.users[0]) || {};
    const st = ob.streamSettings || {};
    const net = st.network || 'tcp';
    const tls = st.tlsSettings || {};
    const rl = st.realitySettings || {};
    const ws = st.wsSettings || {}, grpc = st.grpcSettings || {}, hu = st.httpupgradeSettings || {};
    const xh = st.xhttpSettings || {}, h2 = st.httpSettings || {}, kcp = st.kcpSettings || {};
    const tcpHeader = (st.tcpSettings && st.tcpSettings.header) || {};
    const req = tcpHeader.request || {};
    return {
      protocol: ob.protocol,
      address: srv.address || '', port: srv.port || '',
      id: user.id || '', flow: user.flow || '', encryption: user.encryption || 'none',
      alterId: user.alterId || 0, vmessSecurity: user.security || 'auto',
      password: srv.password || '', method: srv.method || 'chacha20-ietf-poly1305',
      network: net === 'raw' ? 'tcp' : net,
      security: st.security || 'none',
      sni: tls.serverName || rl.serverName || '',
      fp: tls.fingerprint || rl.fingerprint || '',
      alpn: (tls.alpn || []).join(','),
      allowInsecure: !!tls.allowInsecure,
      pcs: tls.pinnedPeerCertSha256 || '', vcn: tls.verifyPeerCertByName || '',
      pbk: rl.publicKey || '', sid: rl.shortId || '', spx: rl.spiderX || '',
      path: ws.path || hu.path || xh.path || h2.path || (req.path || [])[0] || '',
      host: ws.host || (ws.headers && ws.headers.Host) || hu.host || xh.host || (h2.host || []).join(',') || ((req.headers && req.headers.Host) || []).join(',') || '',
      serviceName: grpc.serviceName || '',
      mode: net === 'grpc' ? (grpc.multiMode ? 'multi' : 'gun') : (xh.mode || 'auto'),
      headerType: tcpHeader.type || (kcp.header && kcp.header.type) || 'none',
      seed: kcp.seed || '',
    };
  }

  function outboundFromFields(f, base) {
    const port = parseInt(f.port, 10);
    let ob;
    if (f.protocol === 'vless') {
      ob = { protocol: 'vless', settings: { vnext: [{ address: f.address, port, users: [clean({ id: f.id, encryption: f.encryption || 'none', flow: f.flow })] }] } };
    } else if (f.protocol === 'vmess') {
      ob = { protocol: 'vmess', settings: { vnext: [{ address: f.address, port, users: [{ id: f.id, alterId: parseInt(f.alterId || 0, 10), security: f.vmessSecurity || 'auto' }] }] } };
    } else if (f.protocol === 'trojan') {
      ob = { protocol: 'trojan', settings: { servers: [{ address: f.address, port, password: f.password }] } };
    } else if (f.protocol === 'shadowsocks') {
      return { protocol: 'shadowsocks', settings: { servers: [{ address: f.address, port, method: f.method, password: f.password }] } };
    } else {
      return base; // unknown protocol: keep as is
    }
    ob.streamSettings = buildStream({
      address: f.address, network: f.network, security: f.security, sni: f.sni, fp: f.fp, alpn: f.alpn,
      pbk: f.pbk, sid: f.sid, spx: f.spx, path: f.path, host: f.host, serviceName: f.serviceName,
      mode: f.network === 'grpc' ? (f.mode === 'multi' ? 'multi' : undefined) : f.mode,
      headerType: f.headerType, seed: f.seed, allowInsecure: f.allowInsecure, pcs: f.pcs,
      vcn: f.vcn !== undefined ? f.vcn : (((base && base.streamSettings) || {}).tlsSettings || {}).verifyPeerCertByName,
    });
    return ob;
  }

  // ---------- share link ----------
  function b64encode(str) {
    const bytes = new TextEncoder().encode(str);
    let bin = '';
    bytes.forEach((b) => { bin += String.fromCharCode(b); });
    return btoa(bin);
  }

  function toLink(p) {
    if (p.dynamicUrl && p.link) return p.link;
    const ob = p.outbound || {};
    if (ob.protocol === 'hysteria') {
      const st = ob.streamSettings || {}, t = st.tlsSettings || {}, fm = st.finalmask || {}, q = fm.quicParams || {};
      const sal = (fm.udp || []).find((x) => x.type === 'salamander');
      const qs = new URLSearchParams();
      if (t.serverName) qs.set('sni', t.serverName);
      if (t.allowInsecure) qs.set('insecure', '1');
      if (t.pinnedPeerCertSha256) qs.set('pinSHA256', t.pinnedPeerCertSha256);
      if (sal) { qs.set('obfs', 'salamander'); qs.set('obfs-password', sal.settings.password); }
      if (q.udpHop && q.udpHop.ports) qs.set('mport', q.udpHop.ports);
      if (q.brutalUp) qs.set('upmbps', parseFloat(q.brutalUp));
      if (q.brutalDown) qs.set('downmbps', parseFloat(q.brutalDown));
      const s = ob.settings || {}, h = /:/.test(s.address) ? `[${s.address}]` : s.address;
      return `hysteria2://${encodeURIComponent((st.hysteriaSettings || {}).auth || '')}@${h}:${s.port}/?${qs.toString()}#${encodeURIComponent(p.name || '')}`;
    }
    if (ob.protocol === 'wireguard') {
      const s = ob.settings || {}, pe = (s.peers || [])[0] || {};
      const qs = new URLSearchParams();
      qs.set('publickey', pe.publicKey || '');
      if (pe.preSharedKey) qs.set('presharedkey', pe.preSharedKey);
      qs.set('address', (s.address || []).join(','));
      if (s.reserved) qs.set('reserved', s.reserved.join(','));
      if (s.mtu) qs.set('mtu', s.mtu);
      if (pe.keepAlive) qs.set('keepalive', pe.keepAlive);
      if (pe.allowedIPs) qs.set('allowedips', pe.allowedIPs.join(','));
      if (s.remoteDNS) qs.set('dns', s.remoteDNS.join(','));
      return `wireguard://${encodeURIComponent(s.secretKey || '')}@${pe.endpoint}/?${qs.toString()}#${encodeURIComponent(p.name || '')}`;
    }
    const f = fieldsFromOutbound(p.outbound || {});
    const name = encodeURIComponent(p.name || '');
    const host = /:/.test(f.address) ? `[${f.address}]` : f.address;
    if (f.protocol === 'shadowsocks') {
      return `ss://${b64encode(`${f.method}:${f.password}`).replace(/=+$/, '')}@${host}:${f.port}#${name}`;
    }
    if (f.protocol === 'vmess') {
      const j = {
        v: '2', ps: p.name || '', add: f.address, port: String(f.port), id: f.id, aid: String(f.alterId || 0), scy: f.vmessSecurity,
        net: f.network, type: f.network === 'grpc' ? (f.mode === 'multi' ? 'multi' : 'gun') : f.headerType, host: f.host,
        path: f.network === 'grpc' ? f.serviceName : f.path, tls: f.security === 'none' ? '' : f.security, sni: f.sni, alpn: f.alpn, fp: f.fp,
      };
      if (f.pcs) j.pcs = f.pcs;
      if (f.vcn) j.vcn = f.vcn;
      return 'vmess://' + b64encode(JSON.stringify(j));
    }
    if (f.protocol !== 'vless' && f.protocol !== 'trojan') return p.link || '';
    const q = new URLSearchParams();
    if (f.protocol === 'vless') { q.set('encryption', f.encryption || 'none'); if (f.flow) q.set('flow', f.flow); }
    q.set('security', f.security);
    if (f.sni) q.set('sni', f.sni);
    if (f.fp) q.set('fp', f.fp);
    if (f.alpn) q.set('alpn', f.alpn);
    if (f.security === 'reality') { if (f.pbk) q.set('pbk', f.pbk); if (f.sid) q.set('sid', f.sid); if (f.spx) q.set('spx', f.spx); }
    if (f.allowInsecure) q.set('allowInsecure', '1');
    if (f.security === 'tls' && f.pcs) q.set('pcs', f.pcs);
    if (f.security === 'tls' && f.vcn) q.set('vcn', f.vcn);
    q.set('type', f.network);
    if (['ws', 'httpupgrade', 'xhttp', 'http'].includes(f.network) || (f.network === 'tcp' && f.headerType === 'http')) {
      if (f.path) q.set('path', f.path);
      if (f.host) q.set('host', f.host);
    }
    if (f.network === 'tcp' && f.headerType === 'http') q.set('headerType', 'http');
    if (f.network === 'kcp' && f.headerType !== 'none') q.set('headerType', f.headerType);
    if (f.network === 'kcp' && f.seed) q.set('seed', f.seed);
    if (f.network === 'grpc') { q.set('serviceName', f.serviceName); if (f.mode === 'multi') q.set('mode', 'multi'); }
    if (f.network === 'xhttp' && f.mode) q.set('mode', f.mode);
    const user = f.protocol === 'vless' ? f.id : encodeURIComponent(f.password);
    return `${f.protocol}://${user}@${host}:${f.port}?${q.toString()}#${name}`;
  }

  // ssconf://host/path -> https://host/path (Outline dynamic access key)
  function ssconfToHttps(link) {
    const m = String(link).trim().match(/^ssconf:\/\/([^#]+)(#.*)?$/i);
    if (!m) return null;
    return { url: 'https://' + m[1], name: m[2] ? safeDecode(m[2].slice(1)) : '' };
  }

  // Body returned by an ssconf URL: JSON or an ss:// line
  function parseOutlineDynamic(body, name) {
    const t = String(body || '').trim();
    let p = null;
    if (t[0] === '{') {
      const j = JSON.parse(t);
      if (j.error) throw new Error(j.error.message || 'Outline server returned an error');
      p = ssFromJson(j, 'outline');
    } else if (/^ss:\/\//i.test(t)) {
      p = parseShadowsocks(t.split(/\s+/)[0]);
      p.kind = 'outline';
    }
    if (!p) throw new Error('Unreadable Outline key response');
    if (name) p.name = name;
    return p;
  }

  const api = { parseInput, parseLink, parseWgConf, endpointOf, buildXrayConfig, b64decode, ssconfToHttps, parseOutlineDynamic, buildStream, fieldsFromOutbound, outboundFromFields, toLink };
  root.V2Parser = api;
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
})(typeof self !== 'undefined' ? self : globalThis);
