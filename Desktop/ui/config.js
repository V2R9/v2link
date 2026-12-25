// Builds the full Xray config for V2Link Desktop (proxy / TUN modes, rules, firewall blocks, stats).
(function (root) {
  'use strict';

  // kinds of sites the Firewall page can block; the names are lists inside geosite.dat
  const BLOCK_LISTS = {
    adult: ['category-porn'], social: ['category-social-media-!cn'], games: ['category-games'],
    video: ['youtube', 'netflix', 'twitch', 'tiktok', 'disney', 'primevideo', 'dailymotion', 'vimeo', 'hulu', 'bilibili'],
  };
  const PRIVATE_V4 = ['127.0.0.0/8', '10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '169.254.0.0/16', '100.64.0.0/10', '224.0.0.0/4', '255.255.255.255/32'];
  const PRIVATE_V6 = ['::1/128', 'fc00::/7', 'fe80::/10', 'ff00::/8'];
  const TUN_V4 = '172.19.0.1';
  const TUN_V6 = 'fdfe:dcba:9876::1';

  const isIpLit = (h) => /^[\d.]+$/.test(h) || String(h).includes(':');
  const hostOf = (addr) => String(addr).replace(/^[a-z+]+:\/\//i, '').replace(/\/.*$/, '').replace(/^\[(.*)\](:\d+)?$/, '$1').replace(/:\d+$/, '');

  // A DNS choice (preset id, 'system' or a literal address) → Xray DNS server addresses
  function dnsAddrs(s, v, remote) {
    if (!v || v === 'system' || v === 'localhost') return ['localhost'];
    const p = root.V2Common && root.V2Common.dnsFind(s, v);
    // both addresses of a service, also when it is asked with encryption: they are asked side by side, and the first answer counts
    if (p) return remote && s.dnsEncrypted !== false && p.doh ? [p.doh, ...(p.v4[1] && p.doh.includes('//' + p.v4[0] + '/') ? [p.doh.replace(p.v4[0], p.v4[1])] : [])] : p.v4.slice(0, 2);
    return String(v).split(/[\s,]+/).filter(Boolean).slice(0, 2);
  }
  function parseHosts(text) {
    const out = {};
    for (const line of String(text || '').split(/\r?\n/)) {
      const t = line.replace(/#.*$/, '').trim().split(/\s+/);
      if (t.length < 2) continue;
      const [a, b] = isIpLit(t[0]) ? [t[1], t[0]] : [t[0], t[1]];
      if (a && b && isIpLit(b) && !isIpLit(a)) out[a.toLowerCase()] = b;
    }
    return out;
  }

  const XMUX = { maxConcurrency: '6-10', hMaxRequestTimes: '600-900', hMaxReusableSecs: '60-120', hKeepAlivePeriod: 15 };
  const MUX_PROTOCOLS = ['vless', 'vmess', 'trojan', 'shadowsocks'];
  // Mux keeps one warm connection to the server and runs every request inside it (no new handshake per site).
  function muxEligible(ob) {
    if (!ob || !MUX_PROTOCOLS.includes(ob.protocol)) return false;
    const flow = ob.settings && ob.settings.vnext && ob.settings.vnext[0] && ob.settings.vnext[0].users && ob.settings.vnext[0].users[0] && ob.settings.vnext[0].users[0].flow;
    const net = ob.streamSettings && ob.streamSettings.network;
    return !flow && net !== 'xhttp';
  }
  function muxActive(s, profile) { return !!(s.mux && profile && !profile.noMux && muxEligible(profile.outbound)); }

  const isPrivateHost = (h) => /^(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|169\.254\.|localhost$|::1$|f[cd][0-9a-f]{2}:)/i.test(h) || /\.(lan|local|internal|home\.arpa)$/i.test(h);
  function plainVlessAddress(o) {
    if (!o || o.protocol !== 'vless') return null;
    const sec = (o.streamSettings && o.streamSettings.security) || 'none';
    const enc = o.settings && o.settings.vnext && o.settings.vnext[0] && o.settings.vnext[0].users && o.settings.vnext[0].users[0] && o.settings.vnext[0].users[0].encryption;
    if (sec !== 'none' || (enc && enc !== 'none')) return null;
    const addr = o.settings && o.settings.vnext && o.settings.vnext[0] && o.settings.vnext[0].address;
    return addr && !isPrivateHost(addr) ? addr : null;
  }

  // XHTTP can download through a second server ("downloadSettings", often a CDN name): its own address and stream
  function xhttpDownload(ob) {
    const x = ob && ob.streamSettings && ob.streamSettings.xhttpSettings;
    const d = x && ((x.extra && x.extra.downloadSettings) || x.downloadSettings);
    return d && typeof d === 'object' && d.address ? d : null;
  }

  // which TLS server an outbound talks to, for certificate pinning: host|port|sni
  function pinKey(ob) {
    const st = (ob && ob.streamSettings) || {};
    if (!st.tlsSettings || !st.tlsSettings.allowInsecure || st.tlsSettings.pinnedPeerCertSha256) return null;
    const s = ob.settings || {};
    const srv = (s.vnext && s.vnext[0]) || (s.servers && s.servers[0]) || s;
    if (!srv.address || !srv.port) return null;
    return `${srv.address}|${srv.port}|${st.tlsSettings.serverName || ''}`;
  }

  function prepareOutbound(ob, tag, s, profile, ctx) {
    const o = JSON.parse(JSON.stringify(ob));
    o.tag = tag;
    const ss = o.streamSettings;
    // Xray 26 removed the HTTP/2 transport; its replacement is XHTTP stream-one
    if (ss && (ss.network === 'http' || ss.network === 'h2')) {
      const h = ss.httpSettings || {};
      ss.network = 'xhttp';
      ss.xhttpSettings = { path: h.path || '/', mode: 'stream-one', ...(h.host && h.host[0] ? { host: h.host[0] } : {}) };
      delete ss.httpSettings;
    }
    // Xray 26 refuses VLESS without TLS/REALITY to a public address. When the user allows it, the server is
    // reached through a private alias that Xray's own DNS maps to the real address.
    const plain = plainVlessAddress(o);
    if (plain) {
      if (!s.allowPlainVless) {
        const e = new Error('This server uses VLESS without TLS or REALITY, so its traffic is not encrypted. Xray 26 refuses such servers by default. If you trust this server, turn on Settings → Connection → Allow Unencrypted VLESS.');
        e.code = 'PLAIN_VLESS';
        throw e;
      }
      const alias = 'v2link-' + (ctx.aliasN++) + '.lan';
      ctx.hosts[alias] = (ctx.hostIps && ctx.hostIps[plain]) || plain;
      o.settings.vnext[0].address = alias;
      o.streamSettings = o.streamSettings || {};
      const so = Object.assign({}, o.streamSettings.sockopt, { domainStrategy: 'UseIP' });
      delete so.dialerProxy; // fragment only matters for TLS
      o.streamSettings.sockopt = so;
    } else {
      if (s.fragment && o.protocol !== 'hysteria' && o.protocol !== 'wireguard') {
        o.streamSettings = o.streamSettings || {};
        o.streamSettings.sockopt = Object.assign({}, o.streamSettings.sockopt, { dialerProxy: 'fragment' });
      }
      // the server's name was resolved before connecting: Xray uses that address instead of asking Windows each time
      // (faster, and in TUN mode the lookup can't loop back into the tunnel)
      const st = o.settings || {};
      if (o.protocol === 'wireguard') {
        for (const peer of st.peers || []) {
          const m = String(peer.endpoint || '').match(/^(.+):(\d+)$/);
          if (m && !isIpLit(m[1]) && ctx.hostIps[m[1]]) peer.endpoint = (ctx.hostIps[m[1]].includes(':') ? `[${ctx.hostIps[m[1]]}]` : ctx.hostIps[m[1]]) + ':' + m[2];
        }
      } else {
        const srv = (st.vnext && st.vnext[0]) || (st.servers && st.servers[0]) || st;
        const addr = srv && srv.address;
        if (addr && !isIpLit(addr) && ctx.hostIps[addr]) {
          ctx.hosts[addr] = ctx.hostIps[addr];
          o.streamSettings = o.streamSettings || {};
          o.streamSettings.sockopt = Object.assign({}, o.streamSettings.sockopt, { domainStrategy: 'UseIP' });
        }
        // the XHTTP download server too: otherwise Xray looks its name up through its own DNS, which goes through
        // this same tunnel. When the download connection drops after the cached answer expired, the tunnel can't be
        // rebuilt and every request fails until the user reconnects.
        const dl = xhttpDownload(o);
        if (dl && !isIpLit(dl.address) && ctx.hostIps[dl.address]) {
          ctx.hosts[dl.address] = ctx.hostIps[dl.address];
          dl.sockopt = Object.assign({}, dl.sockopt, { domainStrategy: 'UseIP' });
        }
      }
    }
    // XHTTP runs many requests inside a few long-lived connections, and Xray keeps reusing each one for 30-50
    // minutes. When the network chokes one of them (it stays open but nothing gets through), every new request
    // lands in it and fails until it expires: "request failed" for most of an hour. Taking new requests to a
    // fresh connection every 1-2 minutes, and spreading them over a few connections, keeps a choked one short-lived.
    // A server link that sets its own xmux keeps it.
    const xs = o.streamSettings && o.streamSettings.network === 'xhttp' && o.streamSettings.xhttpSettings;
    if (xs) {
      const withXmux = (x) => {
        if (x.xmux || (x.extra && x.extra.xmux)) return;
        x.extra = Object.assign({}, x.extra, { xmux: { ...XMUX } });
      };
      withXmux(xs);
      const dl = xhttpDownload(o);
      if (dl && (!dl.network || dl.network === 'xhttp')) withXmux((dl.xhttpSettings = dl.xhttpSettings || {}));
    }
    // Xray 26 removed "allowInsecure"; use the certificate pin fetched at connect time instead
    const tls = o.streamSettings && o.streamSettings.tlsSettings;
    // servers saved before V2Link read "pcs" from links: take the certificate pin from the saved link
    if (tls && !tls.pinnedPeerCertSha256 && profile && profile.link) {
      const m = /[?&](?:pcs|pinSHA256)=([0-9a-f]{64})(?![0-9a-f])/i.exec(profile.link);
      if (m) tls.pinnedPeerCertSha256 = m[1];
    }
    if (tls && tls.allowInsecure) {
      const key = pinKey(o); // before allowInsecure is removed
      delete tls.allowInsecure;
      if (!tls.pinnedPeerCertSha256) {
        const pin = ctx.pins && ctx.pins[key];
        if (!pin) {
          const e = new Error(o.protocol === 'hysteria'
            ? 'This Hysteria2 server uses a self-signed certificate ("insecure"). Xray 26 can only accept it with the certificate fingerprint: ask your provider for the pinSHA256 value and add it to the link.'
            : 'This server uses a self-signed certificate ("allowInsecure"), and V2Link could not read it to pin it. Check that the server is online and try again.');
          e.code = 'NEED_PIN';
          throw e;
        }
        tls.pinnedPeerCertSha256 = pin;
      }
    }
    if (muxActive(s, profile)) {
      // QUIC inside Mux is slow; rejecting it makes browsers switch to TCP at once instead of waiting
      // UDP (voice chat, games) is not put inside the shared Mux connection: there a big download delays every voice
      // packet behind it and the ping jumps. Each UDP flow gets its own connection to the server instead.
      o.mux = { enabled: true, concurrency: Number(s.muxConcurrency) || 8, xudpConcurrency: -1 };
    }
    return o;
  }

  // 1.2.3.4-1.2.3.40 → list of CIDRs (IPv4 only; IPv6 ranges are passed through unchanged)
  function rangeToCidrs(v) {
    if (!v.includes('-')) return [v];
    const toInt = (s) => s.split('.').reduce((a, x) => a * 256 + Number(x), 0);
    const toIp = (n) => [24, 16, 8, 0].map((sh) => Math.floor(n / 2 ** sh) % 256).join('.');
    const [a, b] = v.split('-').map((x) => x.trim());
    if (a.includes(':')) return [a + '/128', b + '/128'];
    let start = toInt(a); const end = toInt(b);
    const out = [];
    while (start <= end && out.length < 256) {
      let size = 32;
      while (size > 0) {
        const block = 2 ** (32 - (size - 1));
        if (start % block !== 0 || start + block - 1 > end) break;
        size--;
      }
      out.push(toIp(start) + '/' + size);
      start += 2 ** (32 - size);
    }
    return out;
  }

  function ruleKey(r) {
    switch (r.type) {
      case 'domain': return ['domain', ['domain:' + r.value]];
      case 'ip': return ['ip', rangeToCidrs(r.value)];
      case 'app': { const n = String(r.value).split(/[\\/]/).pop(), f = String(r.path || '').split(/[\\/]/).pop(); return ['process', [...new Set([n, n.toLowerCase(), ...(f.toLowerCase() === n.toLowerCase() ? [f] : [])])]]; }
      case 'geosite': return ['domain', ['geosite:' + r.value]];
      case 'geoip': return ['ip', ['geoip:' + r.value]];
      default: return null;
    }
  }

  // st: { settings, profiles, firewall }, profile: active server
  function buildConfig(st, profile, opts) {
    const s = st.settings;
    const ctx = { hosts: {}, aliasN: 0, hostIps: (opts && opts.hostIps) || {}, pins: (opts && opts.pins) || {} };
    const tun = s.mode === 'tun';
    const listen = s.allowLan ? '0.0.0.0' : '127.0.0.1';
    const sniffing = { enabled: true, destOverride: ['http', 'tls', 'quic'], routeOnly: true };
    const probePort = Number(s.probePort) || 10816;
    const strategy = s.dnsIpv6 ? 'UseIP' : 'UseIPv4';

    const inbounds = [
      { tag: 'socks-in', listen, port: Number(s.socksPort), protocol: 'socks', settings: { auth: 'noauth', udp: true }, sniffing },
      { tag: 'http-in', listen, port: Number(s.httpPort), protocol: 'http', settings: {}, sniffing },
      // test ports for V2Link itself (speed test, site test, connection test): one always uses the VPN, one never does
      { tag: 'probe-vpn', listen: '127.0.0.1', port: probePort, protocol: 'http', settings: {}, sniffing },
      { tag: 'probe-direct', listen: '127.0.0.1', port: probePort + 1, protocol: 'http', settings: {}, sniffing },
      // LAN between friends: this PC's second way out, always through the VPN server whatever the rules say
      { tag: 'mesh-in', listen: '127.0.0.1', port: probePort + 2, protocol: 'socks', settings: { auth: 'noauth', udp: true } },
    ];
    if (tun) {
      const dns = String(s.tunDns || '').split(/[\s,]+/).filter(Boolean);
      inbounds.push({
        tag: 'tun-in', protocol: 'tun',
        settings: {
          name: 'V2Link', desc: 'V2Link', mtu: Number(s.tunMtu) || 1500,
          gateway: s.tunIpv6 ? [TUN_V4 + '/30', TUN_V6 + '/126'] : [TUN_V4 + '/30'],
          dns: dns.length ? dns : ['1.1.1.1'],
          autoSystemRoutingTable: s.tunIpv6 ? ['0.0.0.0/0', '::/0'] : ['0.0.0.0/0'],
          autoOutboundsInterface: 'auto',
          ...(s.tunLeak ? { autoSystemWfpBlockLeak: ['dns', 'misconfigtun'] } : {}),
        },
        // In TUN, apps connect to addresses their DNS gave them. If that DNS was filtered (10.10.34.x), routeOnly would
        // still send the connection to the fake address; using the real site name from TLS/HTTP fixes that.
        sniffing: { enabled: true, destOverride: ['http', 'tls', 'quic'], routeOnly: false },
      });
    }

    // ---- outbounds ----
    // Auto: every server in the pool is an outbound "auto-N"; Xray measures them and uses the fastest one that works
    const pool = profile.auto ? (profile.pool || []) : null;
    if (pool && !pool.length) throw new Error('No servers to choose from');
    let outbounds;
    if (pool) {
      // servers that can't be used here (e.g. unencrypted VLESS while that is off) are left out of the pool
      outbounds = []; let firstErr = null;
      pool.forEach((m, i) => { try { outbounds.push(prepareOutbound(m.outbound, 'auto-' + i, s, m, ctx)); } catch (e) { firstErr = firstErr || e; } });
      if (!outbounds.length) throw firstErr || new Error('No servers to choose from');
    } else if (profile.none) {
      // no server: V2Link's DNS, block lists, rules, anti-filtering and shared connections, with your own address
      outbounds = [{ tag: 'proxy', protocol: 'freedom', settings: { domainStrategy: strategy }, streamSettings: { sockopt: s.fragment ? { dialerProxy: 'fragment' } : { tcpNoDelay: true } } }];
    } else outbounds = [prepareOutbound(profile.outbound, 'proxy', s, profile, ctx)];
    const enabledRules = (s.rules || []).filter((r) => r.enabled !== false);
    const extraServers = new Map();
    for (const r of enabledRules) {
      if (r.action !== 'proxy' || !r.serverId || r.serverId === profile.id || extraServers.has(r.serverId)) continue;
      const p = (st.profiles || []).find((x) => x.id === r.serverId);
      if (p) extraServers.set(r.serverId, 'srv-' + r.serverId);
    }
    // Voice & games (UDP) can use their own server: Discord voice, game traffic. 'auto' = the server that tests best for UDP
    let udpTarget = null; // { outboundTag } or { balancerTag }
    const udpPool = s.udpServer === 'auto' ? ((opts && opts.udpPool) || []).slice(0, 12) : [];
    if (s.udpServer && s.routing !== 'selected') {
      // 'direct': calls and games skip the VPN (lowest ping, when the network does not block them)
      if (s.udpServer === 'direct') udpTarget = { outboundTag: 'direct' };
      else if (s.udpServer === 'auto' && udpPool.length) {
        udpPool.forEach((m, i) => { try { outbounds.push(prepareOutbound(m.outbound, 'udp-' + i, s, m, ctx)); } catch (e) { /* unusable here */ } });
        if (outbounds.some((o) => /^udp-/.test(o.tag))) udpTarget = { balancerTag: 'voice' };
      } else if (s.udpServer !== profile.id && s.udpServer !== 'auto' && s.udpServer !== 'direct') {
        const up = (st.profiles || []).find((x) => x.id === s.udpServer);
        if (up) {
          if (!extraServers.has(up.id)) extraServers.set(up.id, 'srv-' + up.id);
          udpTarget = { outboundTag: extraServers.get(up.id) };
        }
      }
    }
    for (const [id, tag] of extraServers) { const xp = st.profiles.find((x) => x.id === id); outbounds.push(prepareOutbound(xp.outbound, tag, s, xp, ctx)); }
    // direct connections resolve names with V2Link's DNS below (never Windows', which may be filtered or loop into TUN)
    outbounds.push({ tag: 'direct', protocol: 'freedom', settings: { domainStrategy: strategy } });
    outbounds.push({ tag: 'block', protocol: 'blackhole' });
    if (tun) outbounds.push({ tag: 'dns-out', protocol: 'dns', settings: { nonIPQuery: 'reject' } });
    if (opts && opts.lanSocks) outbounds.push({ tag: 'lan', protocol: 'socks', settings: { servers: [{ address: '127.0.0.1', port: Number(opts.lanSocks) }] }, ...(tun && opts.loop ? { streamSettings: { sockopt: { interface: opts.loop } } } : {}) });
    if (s.fragment) {
      outbounds.push({
        tag: 'fragment', protocol: 'freedom',
        settings: { domainStrategy: strategy, fragment: { packets: s.fragPackets || 'tlshello', length: s.fragLength || '100-200', interval: s.fragInterval || '10-20' } },
        streamSettings: { sockopt: { tcpNoDelay: true } },
      });
    }

    // ---- routing (first match wins) ----
    const rules = [];
    const fw = st.firewall || {};
    const dnsTag = 'dns-query';
    rules.push({ type: 'field', inboundTag: ['probe-vpn', 'mesh-in'], outboundTag: 'proxy' });
    rules.push({ type: 'field', inboundTag: ['probe-direct'], outboundTag: 'direct' });
    // TUN: every DNS question from every app is answered by V2Link's DNS (no filtered answers, no leaks)
    // (dnsVpn 'live': they are changed to the VPN while the core runs. Its own lookups would hold on to the old way for as long as
    // somebody asks, so the questions go to the server they were meant for)
    if (tun) rules.push({ type: 'field', inboundTag: ['tun-in'], port: '53', outboundTag: opts && opts.dnsVpn === 'live' ? 'proxy' : 'dns-out' });
    // V2Link's server tests (xray-test.exe) measure each server directly, not through this tunnel
    if (tun) rules.push({ type: 'field', inboundTag: ['tun-in'], process: ['xray-test.exe'], outboundTag: 'direct' });
    // Windows asks every network card for names of devices at home (LLMNR, mDNS), this one too. The real cards answer that;
    // from here each question would only keep a connection open for minutes.
    if (tun) rules.push({ type: 'field', inboundTag: ['tun-in'], network: 'udp', port: '5353,5355', outboundTag: 'block' });
    const blockedIps = (fw.ips || []).filter((x) => x.enabled !== false).flatMap((x) => rangeToCidrs(x.value));
    // (the engine compares names letter by letter, so every way a program's name was seen written goes in; Windows' own services share one name and are left to its firewall)
    const spelled = (n) => [n, n.toLowerCase(), ...((st.exeNames || {})[n.toLowerCase()] || [])], blockedApps = [...new Set((fw.apps || []).filter((x) => x.enabled !== false && !String(x.path).includes('|')).flatMap((x) => [String(x.path || x.name).split(/[\\/]/).pop(), ...(x.files || [])]).filter(Boolean).flatMap(spelled))];
    if (blockedApps.length) rules.push({ type: 'field', process: blockedApps, outboundTag: 'block' });
    if (blockedIps.length) rules.push({ type: 'field', ip: blockedIps, outboundTag: 'block' });
    // QUIC through a proxy breaks partway on many servers (long streams stall: chat apps, video). In proxy mode
    // browsers never use it; in TUN they would, so it is rejected there unless the user allows it, and they use TCP.
    if (s.blockQuic || (tun && !s.tunQuic)) rules.push({ type: 'field', network: 'udp', port: '443', outboundTag: 'block' });
    if (opts && opts.lanSocks) rules.push({ type: 'field', ip: ['10.77.0.0/16'], outboundTag: 'lan' }); // V2Link LAN
    rules.push({ type: 'field', ip: [...PRIVATE_V4, ...PRIVATE_V6], outboundTag: 'direct' });
    rules.push({ type: 'field', domain: ['domain:localhost', 'regexp:\\.local$', 'regexp:\\.lan$'], outboundTag: 'direct' });

    const order = { app: 0, domain: 1, ip: 2, geosite: 3, geoip: 4 };
    const sorted = enabledRules.slice().sort((a, b) => {
      if (order[a.type] !== order[b.type]) return order[a.type] - order[b.type];
      if (a.type === 'domain') return b.value.length - a.value.length;              // most specific first
      if (a.type === 'ip') return (Number(b.value.split('/')[1]) || 32) - (Number(a.value.split('/')[1]) || 32);
      return 0;
    });
    let needIp = blockedIps.length > 0;
    const apps = new Map(), known = new Set(); // which program a connection belongs to is the slowest question there is: ask it once per way, not once per app
    for (const r of sorted) {
      const k = ruleKey(r);
      if (!k) continue;
      const tag = r.action === 'block' ? 'block' : r.action === 'direct' ? 'direct' : (extraServers.get(r.serverId) || 'proxy');
      if (k[0] === 'process') {
        const names = [...new Set(k[1].flatMap(spelled))].filter((x) => !known.has(x)); names.forEach((x) => known.add(x)); if (!names.length) continue;
        if (apps.has(tag)) apps.get(tag).process.push(...names); else { const one = { type: 'field', process: names, outboundTag: tag }; apps.set(tag, one); rules.push(one); }
        continue;
      }
      rules.push({ type: 'field', [k[0]]: k[1], outboundTag: tag });
      if (k[0] === 'ip') needIp = true;
    }
    if (s.adblock) rules.push({ type: 'field', domain: ['geosite:category-ads-all'], outboundTag: 'block' });
    const cats = (s.blockCats || []).flatMap((k) => BLOCK_LISTS[k] || []);
    if (cats.length) rules.push({ type: 'field', domain: cats.map((n) => 'geosite:' + n), outboundTag: 'block' });
    if (s.routing === 'bypass-country' && /^[a-z]{2}$/i.test(s.country || '')) {
      const cc = s.country.toLowerCase();
      const tlds = cc === 'gb' ? ['uk', 'gb'] : [cc];
      rules.push({ type: 'field', domain: tlds.map((t) => 'regexp:\\.' + t + '$'), outboundTag: 'direct' });
      rules.push({ type: 'field', ip: ['geoip:' + cc], outboundTag: 'direct' });
      needIp = true;
    }
    if (udpTarget) rules.push({ type: 'field', network: 'udp', ...udpTarget });
    // Everything else. Without a rule it would go to the first server of the list, and Auto's choice would only count for sites
    // with a rule of their own. With rules by address the last one asks for an address too: a site's name then reaches it only
    // after Xray has looked its address up and tried those rules. That also lets the strategy below be the same for every set of
    // rules; it is the one thing here that a running core can't change.
    if (s.routing === 'selected') rules.push({ type: 'field', network: 'tcp,udp', outboundTag: 'direct' });
    else rules.push({ type: 'field', ...(needIp ? { ip: ['0.0.0.0/0', '::/0'] } : { network: 'tcp,udp' }), outboundTag: 'proxy' });

    // ---- DNS ----
    // Two resolvers: "remote" for sites that use the VPN (through the VPN, so answers are never filtered) and
    // "direct" for sites that connect directly (fast, local answers). Whichever list is shorter gets the domain rules.
    const remote = dnsAddrs(s, s.dnsRemote, true);
    const direct = dnsAddrs(s, s.dnsDirect, false);
    const domainsFor = (action) => enabledRules.filter((r) => r.action === action && (r.type === 'domain' || r.type === 'geosite'))
      .map((r) => (r.type === 'domain' ? 'domain:' + r.value : 'geosite:' + r.value));
    const servers = [];
    if (s.routing === 'selected') {
      const vpnDomains = domainsFor('proxy');
      if (vpnDomains.length) remote.forEach((a) => servers.push({ address: a, domains: vpnDomains, skipFallback: true }));
      servers.push(...direct);
    } else {
      const directDomains = domainsFor('direct');
      if (s.routing === 'bypass-country' && /^[a-z]{2}$/i.test(s.country || '')) {
        const cc = s.country.toLowerCase();
        directDomains.push(...(cc === 'gb' ? ['uk', 'gb'] : [cc]).map((t) => 'regexp:\\.' + t + '$'));
      }
      if (directDomains.length) direct.forEach((a) => servers.push({ address: a, domains: directDomains, skipFallback: true }));
      servers.push(...remote);
    }
    // where the DNS questions themselves go: the direct server directly, the remote one through the VPN
    for (const a of direct) {
      if (a === 'localhost') continue;
      const h = hostOf(a);
      rules.unshift({ type: 'field', inboundTag: [dnsTag], ...(isIpLit(h) ? { ip: [h] } : { domain: ['full:' + h] }), outboundTag: 'direct' });
    }
    rules.splice(direct.filter((a) => a !== 'localhost').length, 0, { type: 'field', inboundTag: [dnsTag], outboundTag: s.dnsViaVpn !== false || (opts && opts.dnsVpn) ? 'proxy' : 'direct' });
    const hosts = Object.assign(parseHosts(s.dnsHosts), ctx.hosts);
    if (pool) for (const r of rules) if (r.outboundTag === 'proxy') { delete r.outboundTag; r.balancerTag = 'best'; }

    // Auto: Xray measures the servers itself (by ping); for speed or voice V2Link tests them and switches the balancer
    // through the API, without reconnecting (calls and downloads keep going)
    const balancers = [];
    if (pool) balancers.push({ tag: 'best', selector: ['auto-'], strategy: { type: 'leastPing' }, fallbackTag: outbounds[0].tag });
    if (udpTarget && udpTarget.balancerTag) balancers.push({ tag: 'voice', selector: ['udp-'], strategy: { type: 'leastPing' }, fallbackTag: outbounds.find((o) => /^udp-/.test(o.tag)).tag });
    const subjects = [...(pool ? ['auto-'] : []), ...(udpTarget && udpTarget.balancerTag ? ['udp-'] : [])];
    const every = s.autoBy === 'ping' || !s.autoBy ? Math.max(1, Number(s.autoEvery) || 1) : 1;
    const apiPort = Number(s.metricsPort || 10813) + 1;

    const cfg = {
      api: { tag: 'api', listen: '127.0.0.1:' + apiPort, services: ['HandlerService', 'RoutingService'] },
      log: { loglevel: s.logLevel || 'warning', access: s.accessLog ? '__ACCESS_LOG__' : 'none', dnsLog: false },
      stats: {},
      metrics: { tag: 'metrics', listen: '127.0.0.1:' + Number(s.metricsPort || 10813) },
      policy: {
        levels: { 0: { statsUserUplink: false, statsUserDownlink: false } },
        system: { statsInboundUplink: true, statsInboundDownlink: true, statsOutboundUplink: true, statsOutboundDownlink: true },
      },
      inbounds,
      outbounds,
      // One after the other, a server that doesn't answer costs four seconds for every name. Side by side it costs nothing. And when
      // nobody answers, the address of yesterday is better than none: it is given at once and looked up again in the background.
      dns: { tag: dnsTag, ...(Object.keys(hosts).length ? { hosts } : {}), servers, queryStrategy: strategy, enableParallelQuery: true, serveStale: true, serveExpiredTTL: 86400 },
      routing: {
        domainStrategy: 'IPIfNonMatch', rules,
        ...(balancers.length ? { balancers } : {}),
      },
      ...(subjects.length ? {
        observatory: { subjectSelector: subjects, probeUrl: 'https://www.gstatic.com/generate_204', probeInterval: every + 'm', enableConcurrency: true },
      } : {}),
    };
    if (s.hopServer) addHop(cfg, st, s, profile, ctx);
    if (opts && opts.links) applyLinks(cfg, opts.links);
    return cfg;
  }

  // ---- changes while the core runs ----
  // The core takes new outbounds and new rules through its API. An outbound that changed (another server, another way out) is
  // added under a new name and the rules are pointed at it: new connections use it, and what runs over the old one goes on
  // to its end. Nothing is cut. old, next: configs as built, with plain tags; names: plain tag → its name in the running core.
  const viaOf = (o) => { const dl = xhttpDownload(o); return [o.streamSettings, dl].map((x) => x && x.sockopt && x.sockopt.dialerProxy).filter(Boolean); };
  function livePlan(old, next, names, gen, force) {
    const rest = ({ routing, outbounds, dns, ...r }) => JSON.stringify([r, routing.domainStrategy, routing.balancers || null]); // eslint-disable-line no-unused-vars
    if (!old || !old.api || rest(old) !== rest(next)) return null;
    const was = new Map(old.outbounds.map((o) => [o.tag, JSON.stringify(o)])), fresh = new Set(next.outbounds.filter((o) => was.get(o.tag) !== JSON.stringify(o) || (force || []).includes(o.tag)).map((o) => o.tag));
    for (let more = true; more;) { more = false; for (const o of next.outbounds) if (!fresh.has(o.tag) && viaOf(o).some((t) => fresh.has(t))) { fresh.add(o.tag); more = true; } }
    const gone = old.outbounds.map((o) => o.tag).filter((t) => !next.outbounds.some((o) => o.tag === t));
    if ([...fresh, ...gone].some((t) => /^(s\.)?(auto|udp)-\d+$/.test(t))) return null; // groups are chosen from by the beginning of their names, and measured from the start
    const now = { ...names }; for (const t of fresh) now[t] = t + '~' + gen; for (const t of gone) delete now[t];
    const at = (t) => now[t] || t, add = [];
    for (const o of next.outbounds) if (fresh.has(o.tag)) {
      const x = JSON.parse(JSON.stringify(o)); if (!inlineAddress(x, (next.dns && next.dns.hosts) || {})) return null; x.tag = at(o.tag);
      const dl = xhttpDownload(x); for (const s of [x.streamSettings, dl]) if (s && s.sockopt && s.sockopt.dialerProxy) s.sockopt.dialerProxy = at(s.sockopt.dialerProxy); add.push(x);
    }
    const routing = JSON.parse(JSON.stringify(next.routing)); for (const r of routing.rules) if (r.outboundTag) r.outboundTag = at(r.outboundTag);
    const used = new Set(next.outbounds.map((o) => at(o.tag))), remove = old.outbounds.map((o) => names[o.tag] || o.tag).filter((t) => !used.has(t) && t !== 'proxy'); // the first one stays: the core sends there what no rule could decide
    return { add, remove, routing, names: now, same: !add.length && !remove.length && JSON.stringify(old.routing) === JSON.stringify(next.routing) };
  }
  /** a running core's list of known names can't grow, so a server that is added later gets its address written into it */
  function inlineAddress(o, hosts) {
    const fix = (holder, ss) => {
      const name = holder && holder.address; if (!name || isIpLit(name)) return true; const ip = [].concat(hosts[name] || [])[0]; if (!ip) return !o.streamSettings && o.protocol === 'freedom'; holder.address = ip;
      // what the core took from the name has to be said now
      if (ss.security === 'tls') { ss.tlsSettings = ss.tlsSettings || {}; if (!ss.tlsSettings.serverName) ss.tlsSettings.serverName = name; }
      const sni = (ss.tlsSettings && ss.tlsSettings.serverName) || (ss.realitySettings && ss.realitySettings.serverName), own = { ws: 'wsSettings', httpupgrade: 'httpupgradeSettings', xhttp: 'xhttpSettings', splithttp: 'splithttpSettings' }[ss.network];
      if (own && !(own.includes('http') && !own.includes('upgrade') && sni)) { const c = (ss[own] = ss[own] || {}); if (!c.host && !(c.headers && (c.headers.Host || c.headers.host))) c.host = name; }
      if (ss.network === 'grpc') { ss.grpcSettings = ss.grpcSettings || {}; if (!ss.grpcSettings.authority) ss.grpcSettings.authority = sni || name; }
      if (ss.sockopt) delete ss.sockopt.domainStrategy; return true;
    };
    const st = o.settings || {}, dl = xhttpDownload(o); if (o.protocol === 'freedom' || o.protocol === 'blackhole' || o.protocol === 'dns' || o.protocol === 'wireguard') return true;
    return fix((st.vnext && st.vnext[0]) || (st.servers && st.servers[0]) || st, o.streamSettings || {}) && (!dl || fix(dl, dl));
  }

  // ---- double VPN ----
  // Every connection to the VPN server is made from inside a first server: that one sees who you are, the second one sees
  // what you open, and neither sees both. Servers that talk UDP themselves can't be reached this way.
  const overUdp = (o) => ['hysteria', 'hysteria2', 'wireguard'].includes(o.protocol) || (o.streamSettings && o.streamSettings.network === 'kcp');
  function addHop(cfg, st, s, profile, ctx) {
    const hop = (st.profiles || []).find((x) => x.id === s.hopServer);
    if (!hop || hop.id === profile.id || profile.none) return;
    const via = (o) => {
      o.streamSettings = o.streamSettings || {};
      o.streamSettings.sockopt = Object.assign({}, o.streamSettings.sockopt, { dialerProxy: 'hop' });
      const dl = xhttpDownload(o); if (dl) dl.sockopt = Object.assign({}, dl.sockopt, { dialerProxy: 'hop' });
    };
    let n = 0;
    for (const o of cfg.outbounds) if (/^(proxy|auto-\d+)$/.test(o.tag) && !overUdp(o)) { via(o); n++; }
    if (!n) throw new Error('Double VPN does not work with this server: it uses UDP. Choose another server, or turn Double VPN off.');
    cfg.outbounds.push(prepareOutbound(hop.outbound, 'hop', { ...s, mux: false }, hop, ctx));
    if (Object.keys(ctx.hosts).length) cfg.dns.hosts = Object.assign({}, cfg.dns.hosts, ctx.hosts);
  }

  // ---- several internet connections ----
  // L: { port, pass, both } of V2Link's own dialer (Road.cs). Every connection to a VPN server goes through it, so it can choose
  // the network card, try the other one when the first doesn't answer, and keep the ping low. The user name tells it what the
  // connection is for: v = through the VPN, u = only uploads, s = steady (calls, games, DNS), d = without the VPN, t = a server test.
  // While TUN is on Xray ties its connections to a real card, and from there this PC itself can't be reached; "loop" is Windows' own card.
  const roads = (L, kinds = 'vusd') => [...kinds].map((k) => ({ tag: 'road-' + k, protocol: 'socks', settings: { servers: [{ address: '127.0.0.1', port: L.port, users: [{ user: k, pass: L.pass }] }] }, ...(L.loop ? { streamSettings: { sockopt: { interface: L.loop } } } : {}) }));
  // Answers that stream for minutes over one connection, and remote sessions: a line that stumbles would end them, so with two
  // lines they prefer the steadier one, like calls and games (Road.cs lets the next one use the other when it is healthy too).
  const STEADY = [{ domain: ['anthropic.com', 'claude.ai', 'claude.com', 'claudeusercontent.com', 'openai.com', 'chatgpt.com', 'cursor.sh', 'githubcopilot.com', 'generativelanguage.googleapis.com'].map((d) => 'domain:' + d) }, { port: '22,3389' }];
  function applyLinks(cfg, L) {
    const via = (o, k) => {
      const dl = xhttpDownload(o), sk = o.streamSettings && o.streamSettings.sockopt;
      if (sk && sk.dialerProxy) { if (dl && !(dl.sockopt && dl.sockopt.dialerProxy)) dl.sockopt = Object.assign({}, dl.sockopt, { dialerProxy: 'road-' + k }); return; } // goes through "fragment" or "hop", and those use the dialer
      o.streamSettings = o.streamSettings || {};
      o.streamSettings.sockopt = Object.assign({}, sk, { dialerProxy: 'road-' + (dl && k === 'v' ? 'u' : k) });
      if (dl) dl.sockopt = Object.assign({}, dl.sockopt, { dialerProxy: 'road-' + k });
    };
    // Many streams inside one connection would all go over the line that connection happens to use. With two lines they are
    // spread over several connections, and the dialer gives each line its part. Settings from the server's own link stay.
    const spread = (o, n) => {
      const ss = o.streamSettings || {}, dl = xhttpDownload(o);
      for (const x of [ss.network === 'xhttp' ? ss.xhttpSettings : null, dl && dl.xhttpSettings]) if (x && x.extra && x.extra.xmux && x.extra.xmux.maxConcurrency === XMUX.maxConcurrency) { const { maxConcurrency, ...rest } = x.extra.xmux; x.extra = { ...x.extra, xmux: { maxConnections: n, ...rest } }; } // eslint-disable-line no-unused-vars
      if (o.mux && o.mux.enabled) o.mux = { ...o.mux, concurrency: Math.min(2, o.mux.concurrency || 2) };
    };
    const main = (o) => /^(proxy|auto-\d+)$/.test(o.tag), calls = [];
    for (const o of cfg.outbounds) {
      if (['blackhole', 'dns', 'loopback'].includes(o.protocol) || o.tag === 'lan') continue;
      if (overUdp(o)) { if (L.card) { o.streamSettings = o.streamSettings || {}; o.streamSettings.sockopt = Object.assign({}, o.streamSettings.sockopt, { interface: L.card }); } continue; }
      if (L.both && main(o)) { const t = JSON.parse(JSON.stringify(o)); t.tag = 's.' + t.tag; via(t, 's'); calls.push(t); spread(o, 8); spread(t, 4); }
      via(o, o.tag === 'direct' ? 'd' : /^(srv|udp)-/.test(o.tag) ? 's' : 'v');
    }
    // Name lookups that don't use the VPN are asked by the core itself. While "Prevent DNS leaks" is on, Windows lets no other
    // program ask, V2Link's dialer neither: sent through it, not a single name would be found.
    const ask = cfg.routing.rules.filter((r) => (r.inboundTag || []).includes(cfg.dns.tag) && r.outboundTag === 'direct');
    if (ask.length) { cfg.outbounds.push({ tag: 'dns-way', protocol: 'freedom', settings: { ...(cfg.outbounds.find((o) => o.tag === 'direct') || {}).settings } }); ask.forEach((r) => { r.outboundTag = 'dns-way'; }); }
    // while downloads are shared, calls, games, DNS and V2Link's own tests keep to the steadier card
    if (calls.length) {
      const R = cfg.routing, pool = (R.balancers || []).find((x) => x.tag === 'best'), own = new Set(['probe-vpn', 'mesh-in', cfg.dns.tag]), rules = [], to = pool ? { balancerTag: 's.best' } : { outboundTag: 's.proxy' };
      if (pool) R.balancers.push({ ...pool, tag: 's.best', selector: ['s.auto-'], fallbackTag: 's.' + pool.fallbackTag });
      for (const r of R.rules) {
        const { outboundTag, balancerTag, ...m } = r;
        if (outboundTag === 'proxy' || balancerTag === 'best') { const rest = m.ip && m.ip.length === 2 && m.ip[0] === '0.0.0.0/0' ? { type: 'field' } : m; if (!rest.inboundTag && !rest.domain && !rest.ip) for (const x of STEADY) rules.push({ ...rest, ...x, ...to }); }
        if ((outboundTag === 'proxy' || balancerTag === 'best') && m.network !== 'tcp') { if ((m.inboundTag || []).some((t) => own.has(t))) { rules.push({ ...m, ...to }); continue; } rules.push({ ...m, network: 'udp', ...to }); }
        rules.push(r);
      }
      rules.push({ type: 'field', network: 'udp', ...to });
      R.rules = rules; cfg.outbounds.push(...calls);
      if (cfg.observatory) cfg.observatory.subjectSelector = [...cfg.observatory.subjectSelector, 's.auto-'];
    }
    cfg.outbounds.push(...roads(L));
  }

  // Server tests: one HTTP port (speed, ping) and one SOCKS port (UDP) per server, each going straight to its server.
  // list: [{ profile }], base: first port. Returns { config, ports: [{ id, http, socks, error }] }.
  function buildBenchConfig(st, list, base, opts) {
    const s = { ...st.settings, mux: false }; // measure the server itself, without Mux
    const ctx = { hosts: {}, aliasN: 0, hostIps: (opts && opts.hostIps) || {}, pins: (opts && opts.pins) || {} };
    const inbounds = [], outbounds = [], rules = [], ports = [];
    list.forEach((p, i) => {
      const socks = base + i;
      try {
        outbounds.push(prepareOutbound(p.outbound, 'b-' + i, s, p, ctx));
        inbounds.push({ tag: 'bs-' + i, listen: '127.0.0.1', port: socks, protocol: 'socks', settings: { auth: 'noauth', udp: true } });
        rules.push({ type: 'field', inboundTag: ['bs-' + i], outboundTag: 'b-' + i });
        ports.push({ id: p.id, socks });
      } catch (e) { ports.push({ id: p.id, error: e.message }); }
    });
    if (s.fragment) {
      outbounds.push({
        tag: 'fragment', protocol: 'freedom',
        settings: { fragment: { packets: s.fragPackets || 'tlshello', length: s.fragLength || '100-200', interval: s.fragInterval || '10-20' } },
        streamSettings: { sockopt: { tcpNoDelay: true } },
      });
    }
    outbounds.push({ tag: 'direct', protocol: 'freedom' });
    if (opts && opts.links) testRoad(outbounds, opts.links);
    return {
      ports,
      config: {
        log: { loglevel: 'warning', access: 'none' },
        inbounds, outbounds,
        dns: { ...(Object.keys(ctx.hosts).length ? { hosts: ctx.hosts } : {}), servers: ['localhost'] },
        routing: { domainStrategy: 'AsIs', rules },
      },
    };
  }

  /** tests use the steady connection too, not whatever Windows would pick */
  function testRoad(outbounds, L) {
    const put = (x) => { x.sockopt = Object.assign({}, x.sockopt, { dialerProxy: 'road-t' }); };
    for (const o of outbounds) {
      if (overUdp(o) || o.protocol === 'blackhole') continue;
      const so = o.streamSettings && o.streamSettings.sockopt; if (!(so && so.dialerProxy)) put(o.streamSettings = o.streamSettings || {});
      const dl = xhttpDownload(o); if (dl && !(dl.sockopt && dl.sockopt.dialerProxy)) put(dl);
    }
    outbounds.push(...roads(L, 't'));
  }

  // The same server with different settings side by side, to find out which suit this line. sets: changes to the settings.
  function buildTuneConfig(st, profile, sets, base, opts) {
    const ctx = { hosts: {}, aliasN: 0, hostIps: (opts && opts.hostIps) || {}, pins: (opts && opts.pins) || {} }, inbounds = [], outbounds = [], rules = [], ports = [];
    sets.forEach((set, i) => {
      const o = prepareOutbound(profile.outbound, 't-' + i, { ...st.settings, ...set }, Object.keys(set).length ? { ...profile, noMux: false } : profile, ctx);
      outbounds.push(o); inbounds.push({ tag: 'ti-' + i, listen: '127.0.0.1', port: base + i, protocol: 'http', settings: {} }); rules.push({ type: 'field', inboundTag: ['ti-' + i], outboundTag: 't-' + i }); ports.push({ http: base + i });
    });
    const s = st.settings;
    if (s.fragment) outbounds.push({ tag: 'fragment', protocol: 'freedom', settings: { fragment: { packets: s.fragPackets || 'tlshello', length: s.fragLength || '100-200', interval: s.fragInterval || '10-20' } }, streamSettings: { sockopt: { tcpNoDelay: true } } });
    if (opts && opts.links) testRoad(outbounds, opts.links);
    return { ports, config: { log: { loglevel: 'warning', access: 'none' }, inbounds, outbounds, dns: { ...(Object.keys(ctx.hosts).length ? { hosts: ctx.hosts } : {}), servers: ['localhost'] }, routing: { domainStrategy: 'AsIs', rules } } };
  }

  function bypassList() {
    return ['localhost', '127.*', '10.*', '172.16.*', '172.17.*', '172.18.*', '172.19.*', '172.2*', '172.30.*', '172.31.*', '192.168.*', '169.254.*', '<local>'].join(';');
  }

  // every server name V2Link should resolve before connecting
  function serverHosts(st, profile) {
    const obs = [...(profile.auto ? (profile.pool || []).map((m) => m.outbound) : [profile.outbound]), ...((st.settings.rules || []).filter((r) => r.enabled !== false && r.action === 'proxy' && r.serverId)
      .map((r) => ((st.profiles || []).find((x) => x.id === r.serverId) || {}).outbound))].filter(Boolean);
    const out = new Set();
    for (const ob of obs) {
      const st2 = ob.settings || {};
      if (ob.protocol === 'wireguard') (st2.peers || []).forEach((p) => { const m = String(p.endpoint || '').match(/^(.+):\d+$/); if (m) out.add(m[1]); });
      else { const srv = (st2.vnext && st2.vnext[0]) || (st2.servers && st2.servers[0]) || st2; if (srv && srv.address) out.add(srv.address); }
      const dl = xhttpDownload(ob);
      if (dl) out.add(dl.address);
    }
    return [...out].filter((h) => !isIpLit(h) && !/\.lan$/.test(h));
  }

  root.V2Config = { livePlan, buildConfig, buildBenchConfig, buildTuneConfig, bypassList, rangeToCidrs, pinKey, muxEligible, muxActive, plainVlessAddress, serverHosts, parseHosts, dnsAddrs, TUN_V4, TUN_V6 };
})(typeof self !== 'undefined' ? self : globalThis);
