// Builds the full Xray config for V2Link Desktop (proxy / TUN modes, rules, firewall blocks, stats).
(function (root) {
  'use strict';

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
    if (p) return remote && s.dnsEncrypted !== false && p.doh ? [p.doh] : p.v4.slice(0, 2);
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
      case 'app': return ['process', [String(r.value).split(/[\\/]/).pop()]];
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
    } else outbounds = [prepareOutbound(profile.outbound, 'proxy', s, profile, ctx)];
    const enabledRules = (s.rules || []).filter((r) => r.enabled !== false);
    const extraServers = new Map();
    for (const r of enabledRules) {
      if (r.action !== 'proxy' || !r.serverId || r.serverId === profile.id || extraServers.has(r.serverId)) continue;
      const p = (st.profiles || []).find((x) => x.id === r.serverId);
      if (p) extraServers.set(r.serverId, 'srv-' + extraServers.size);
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
          if (!extraServers.has(up.id)) extraServers.set(up.id, 'srv-' + extraServers.size);
          udpTarget = { outboundTag: extraServers.get(up.id) };
        }
      }
    }
    for (const [id, tag] of extraServers) { const xp = st.profiles.find((x) => x.id === id); outbounds.push(prepareOutbound(xp.outbound, tag, s, xp, ctx)); }
    // direct connections resolve names with V2Link's DNS below (never Windows', which may be filtered or loop into TUN)
    outbounds.push({ tag: 'direct', protocol: 'freedom', settings: { domainStrategy: strategy } });
    outbounds.push({ tag: 'block', protocol: 'blackhole' });
    if (tun) outbounds.push({ tag: 'dns-out', protocol: 'dns', settings: { nonIPQuery: 'reject' } });
    if (opts && opts.lanSocks) outbounds.push({ tag: 'lan', protocol: 'socks', settings: { servers: [{ address: '127.0.0.1', port: Number(opts.lanSocks) }] } });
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
    rules.push({ type: 'field', inboundTag: ['probe-vpn'], outboundTag: 'proxy' });
    rules.push({ type: 'field', inboundTag: ['probe-direct'], outboundTag: 'direct' });
    // TUN: every DNS question from every app is answered by V2Link's DNS (no filtered answers, no leaks)
    if (tun) rules.push({ type: 'field', inboundTag: ['tun-in'], port: '53', outboundTag: 'dns-out' });
    // V2Link's server tests (xray-test.exe) measure each server directly, not through this tunnel
    if (tun) rules.push({ type: 'field', inboundTag: ['tun-in'], process: ['xray-test.exe'], outboundTag: 'direct' });
    const blockedIps = (fw.ips || []).filter((x) => x.enabled !== false).flatMap((x) => rangeToCidrs(x.value));
    const blockedApps = (fw.apps || []).filter((x) => x.enabled !== false).map((x) => String(x.name || x.path).split(/[\\/]/).pop());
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
    for (const r of sorted) {
      const k = ruleKey(r);
      if (!k) continue;
      const tag = r.action === 'block' ? 'block' : r.action === 'direct' ? 'direct' : (extraServers.get(r.serverId) || 'proxy');
      rules.push({ type: 'field', [k[0]]: k[1], outboundTag: tag });
      if (k[0] === 'ip') needIp = true;
    }
    if (s.adblock) rules.push({ type: 'field', domain: ['geosite:category-ads-all'], outboundTag: 'block' });
    if (s.routing === 'bypass-country' && /^[a-z]{2}$/i.test(s.country || '')) {
      const cc = s.country.toLowerCase();
      const tlds = cc === 'gb' ? ['uk', 'gb'] : [cc];
      rules.push({ type: 'field', domain: tlds.map((t) => 'regexp:\\.' + t + '$'), outboundTag: 'direct' });
      rules.push({ type: 'field', ip: ['geoip:' + cc], outboundTag: 'direct' });
      needIp = true;
    }
    if (udpTarget) rules.push({ type: 'field', network: 'udp', ...udpTarget });
    if (s.routing === 'selected') rules.push({ type: 'field', network: 'tcp,udp', outboundTag: 'direct' });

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
    rules.splice(direct.filter((a) => a !== 'localhost').length, 0, { type: 'field', inboundTag: [dnsTag], outboundTag: s.dnsViaVpn !== false ? 'proxy' : 'direct' });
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

    return {
      log: { loglevel: s.logLevel || 'warning', access: s.accessLog ? '__ACCESS_LOG__' : 'none', dnsLog: false },
      stats: {},
      metrics: { tag: 'metrics', listen: '127.0.0.1:' + Number(s.metricsPort || 10813) },
      policy: {
        levels: { 0: { statsUserUplink: false, statsUserDownlink: false } },
        system: { statsInboundUplink: true, statsInboundDownlink: true, statsOutboundUplink: true, statsOutboundDownlink: true },
      },
      inbounds,
      outbounds,
      dns: { tag: dnsTag, ...(Object.keys(hosts).length ? { hosts } : {}), servers, queryStrategy: strategy },
      routing: {
        domainStrategy: needIp ? 'IPIfNonMatch' : 'AsIs', rules,
        ...(balancers.length ? { balancers } : {}),
      },
      ...(subjects.length ? {
        observatory: { subjectSelector: subjects, probeUrl: 'https://www.gstatic.com/generate_204', probeInterval: every + 'm', enableConcurrency: true },
        api: { tag: 'api', listen: '127.0.0.1:' + apiPort, services: ['RoutingService'] },
      } : {}),
    };
  }

  // Server tests: one HTTP port (speed, ping) and one SOCKS port (UDP) per server, each going straight to its server.
  // list: [{ profile }], base: first port. Returns { config, ports: [{ id, http, socks, error }] }.
  function buildBenchConfig(st, list, base, opts) {
    const s = { ...st.settings, mux: false }; // measure the server itself, without Mux
    const ctx = { hosts: {}, aliasN: 0, hostIps: (opts && opts.hostIps) || {}, pins: (opts && opts.pins) || {} };
    const inbounds = [], outbounds = [], rules = [], ports = [];
    list.forEach((p, i) => {
      const http = base + i * 2, socks = http + 1;
      try {
        outbounds.push(prepareOutbound(p.outbound, 'b-' + i, s, p, ctx));
        inbounds.push({ tag: 'bh-' + i, listen: '127.0.0.1', port: http, protocol: 'http', settings: {} });
        inbounds.push({ tag: 'bs-' + i, listen: '127.0.0.1', port: socks, protocol: 'socks', settings: { auth: 'noauth', udp: true } });
        rules.push({ type: 'field', inboundTag: ['bh-' + i, 'bs-' + i], outboundTag: 'b-' + i });
        ports.push({ id: p.id, http, socks });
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

  root.V2Config = { buildConfig, buildBenchConfig, bypassList, rangeToCidrs, pinKey, muxEligible, muxActive, plainVlessAddress, serverHosts, parseHosts, dnsAddrs, TUN_V4, TUN_V6 };
})(typeof self !== 'undefined' ? self : globalThis);
