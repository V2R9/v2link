// V2Link Desktop — settings, rule model and helpers shared by the UI.
(function (root) {
  'use strict';

  // the project's website (GitHub Pages of the repository in Updater.cs)
  const SITE_URL = 'https://v2r9.github.io/v2link/';

  const DEFAULT_SETTINGS = {
    mode: 'proxy',            // 'proxy' (Windows system proxy) | 'tun' (whole system) | 'manual' (local ports only)
    hotkey: true,             // Ctrl+Alt+V connects / disconnects from anywhere
    browserHost: true,        // let V2Link for Chrome/Edge use this app as its engine
    autoCheckUpdate: true,    // look for a new version on GitHub once a day
    autoPool: 'all',          // Auto (best server) chooses from: 'all' | 'mine' | a subscription id
    autoBy: 'ping',           // Auto picks the server with the best: 'ping' | 'down' | 'up' | 'voice' (UDP for calls and games)
    autoEvery: 5,             // …checked every N minutes
    failover: true,           // when the chosen server stops answering, another one carries the traffic until it is back
    udpServer: '',            // voice & games (UDP): '' = same as the main server | 'direct' = without the VPN | 'auto' = best for voice | a server id
    socksPort: 10808,
    httpPort: 10809,
    metricsPort: 10813,
    allowLan: false,          // let other devices on the network use the local proxy
    routing: 'all',           // traffic without a rule: 'all' | 'bypass-country' | 'selected'
    country: '',
    rules: [],                // [{ id, type: 'domain'|'ip'|'app'|'geosite'|'geoip', value, action: 'proxy'|'direct'|'block', serverId?, enabled }]
    adblock: true,
    blockQuic: false,
    autoConnect: false,
    autoUpdate: true,
    closeToTray: true,
    minimizeToTray: true,
    theme: 'system',
    fragment: false, fragPackets: 'tlshello', fragLength: '100-200', fragInterval: '10-20',
    mux: true, muxConcurrency: 8, keepWarm: true, allowPlainVless: false, speedV2: 1,
    logLevel: 'warning',
    accessLog: true,          // needed for the live domain list in Network
    tunMtu: 1500,
    tunDns: '1.1.1.1, 8.8.8.8',
    tunIpv6: true,
    tunLeak: true,
    tunQuic: false,           // TUN: let QUIC (UDP 443) through the tunnel; off = browsers and Electron apps use TCP
    monitorEvery: 2,
    // DNS
    dnsRemote: 'cloudflare',  // resolves sites that go through the VPN (preset id or an address)
    dnsDirect: 'system',      // resolves sites that connect directly ('system' = Windows' own DNS)
    dnsViaVpn: true,          // send the remote DNS queries through the VPN
    dnsEncrypted: true,       // use DNS-over-HTTPS when the server offers it
    dnsIpv6: false,           // also ask for IPv6 addresses
    dnsHosts: '',             // "domain ip" per line
    dnsCustom: [],            // [{ id, name, v4: [..], doh }] user-added servers
    probePort: 10816,         // local test ports: probePort → always VPN, probePort+1 → always direct
  };

  // Public DNS servers that work everywhere. DNS servers for one country are separate lists (docs/packs/dns-xx.json)
  // that people add with Import on the DNS page.
  const DNS_PRESETS = [
    // group: 'global', or the two-letter country the servers are for (shown first to people in that country)
    { id: 'cloudflare', name: 'Cloudflare', group: 'global', v4: ['1.1.1.1', '1.0.0.1'], doh: 'https://1.1.1.1/dns-query', note: 'Fast and private' },
    { id: 'google', name: 'Google', group: 'global', v4: ['8.8.8.8', '8.8.4.4'], doh: 'https://8.8.8.8/dns-query', note: 'Reliable' },
    { id: 'quad9', name: 'Quad9', group: 'global', v4: ['9.9.9.9', '149.112.112.112'], doh: 'https://9.9.9.9/dns-query', note: 'Blocks malware sites' },
    { id: 'adguard', name: 'AdGuard', group: 'global', v4: ['94.140.14.14', '94.140.15.15'], doh: 'https://94.140.14.14/dns-query', note: 'Blocks ads and trackers' },
    { id: 'cf-family', name: 'Cloudflare Family', group: 'global', v4: ['1.1.1.3', '1.0.0.3'], doh: 'https://1.1.1.3/dns-query', note: 'Blocks malware and adult sites' },
    { id: 'opendns', name: 'OpenDNS', group: 'global', v4: ['208.67.222.222', '208.67.220.220'], doh: 'https://208.67.222.222/dns-query', note: 'Cisco' },
    { id: 'dnssb', name: 'DNS.SB', group: 'global', v4: ['185.222.222.222', '45.11.45.11'], doh: 'https://185.222.222.222/dns-query', note: 'No logs' },
    { id: 'comodo', name: 'Comodo', group: 'global', v4: ['8.26.56.26', '8.20.247.20'], note: 'Blocks malware sites' },
  ];
  // presets that used to be built in: kept as the user's own servers if a setting still points at one
  const LEGACY_DNS = {"alidns": {"name": "AliDNS", "group": "cn", "v4": ["223.5.5.5", "223.6.6.6"], "doh": "https://223.5.5.5/dns-query", "note": "Alibaba", "id": "alidns"}, "dnspod": {"name": "DNSPod", "group": "cn", "v4": ["119.29.29.29", "182.254.116.116"], "note": "Tencent", "id": "dnspod"}, "114dns": {"name": "114DNS", "group": "cn", "v4": ["114.114.114.114", "114.114.115.115"], "id": "114dns"}, "yandex": {"name": "Yandex", "group": "ru", "v4": ["77.88.8.8", "77.88.8.1"], "id": "yandex"}, "yandex-safe": {"name": "Yandex Safe", "group": "ru", "v4": ["77.88.8.88", "77.88.8.2"], "note": "Blocks malware sites", "id": "yandex-safe"}, "shecan": {"name": "Shecan", "group": "ir", "v4": ["178.22.122.100", "185.51.200.2"], "note": "Anti-sanction: opens sites that block Iran", "id": "shecan"}, "electro": {"name": "Electro", "group": "ir", "v4": ["78.157.42.100", "78.157.42.101"], "note": "Anti-sanction", "id": "electro"}, "403": {"name": "403.online", "group": "ir", "v4": ["10.202.10.202", "10.202.10.102"], "note": "Anti-sanction", "id": "403"}, "begzar": {"name": "Begzar", "group": "ir", "v4": ["185.55.226.26", "185.55.225.25"], "note": "Anti-sanction", "id": "begzar"}, "radar": {"name": "Radar Game", "group": "ir", "v4": ["10.202.10.10", "10.202.10.11"], "note": "Gaming: lower ping, opens game servers", "id": "radar"}, "shatel": {"name": "Shatel", "group": "ir", "v4": ["85.15.1.14", "85.15.1.15"], "note": "Internet provider DNS", "id": "shatel"}};
  const dnsList = (s) => [...DNS_PRESETS, ...((s && s.dnsCustom) || [])];
  const dnsFind = (s, id) => dnsList(s).find((x) => x.id === id) || null;

  const DEFAULT_FIREWALL = {
    ips: [],     // [{ id, value, note, enabled }]
    apps: [],    // [{ id, path, name, enabled }]
    ports: [],   // [{ id, port, proto: 'TCP'|'UDP'|'ANY', note, enabled }]
    killSwitch: false,
    ksLan: true,
    ksDns: true,
    ksApps: [],  // program paths allowed when the kill switch blocks everything else
  };

  const uid = () => 'x' + Math.random().toString(36).slice(2, 10) + Date.now().toString(36).slice(-4);

  function cleanDomain(d) {
    return String(d || '').trim().toLowerCase()
      .replace(/^[a-z]+:\/\//, '').replace(/[/:?#].*$/, '').replace(/^\*\./, '').replace(/^www\./, '').replace(/^\.+|\.+$/g, '');
  }
  const isValidDomain = (d) => /^([a-z0-9-]+\.)*[a-z0-9-]+$/i.test(d) && d.length <= 253;

  function isIp(s) {
    s = String(s || '').trim();
    if (/^(\d{1,3})(\.\d{1,3}){3}$/.test(s)) return s.split('.').every((x) => +x <= 255);
    return /^[0-9a-f:]+$/i.test(s) && s.includes(':') && s.split(':').length <= 8;
  }
  function isCidr(s) {
    const [ip, pf, ...rest] = String(s || '').trim().split('/');
    if (rest.length || !isIp(ip)) return false;
    if (pf === undefined) return true;
    const n = Number(pf);
    return Number.isInteger(n) && n >= 0 && n <= (ip.includes(':') ? 128 : 32);
  }
  function isRange(s) {
    const p = String(s || '').split('-').map((x) => x.trim());
    return p.length === 2 && isIp(p[0]) && isIp(p[1]);
  }

  // Guess what the user typed: 'domain' | 'ip' | 'app' | 'geosite' | 'geoip'
  function detectType(v) {
    v = String(v || '').trim();
    if (/^geosite:/i.test(v)) return 'geosite';
    if (/^geoip:/i.test(v)) return 'geoip';
    if (/\.exe$/i.test(v) || /^[a-z]:\\/i.test(v)) return 'app';
    if (isCidr(v) || isRange(v)) return 'ip';
    return 'domain';
  }

  function normalizeRule(r) {
    const o = { ...r };
    if (!o.id) o.id = uid();
    if (!o.type) o.type = o.domain ? 'domain' : detectType(o.value);
    if (o.value == null) o.value = o.domain || '';
    if (o.type === 'domain') { o.value = cleanDomain(o.value); o.domain = o.value; }
    if (o.type === 'geosite' || o.type === 'geoip') o.value = String(o.value).replace(/^geo(site|ip):/i, '').toLowerCase();
    if (!['proxy', 'direct', 'block'].includes(o.action)) o.action = 'proxy';
    if (o.enabled === undefined) o.enabled = true;
    return o;
  }

  // Upgrades extension (v1–v2.1) settings: directList / proxyList / bypass, 'bypass-ir', 'port'
  function normalizeSettings(raw) {
    const s = { ...DEFAULT_SETTINGS, ...(raw || {}) };
    if (raw && raw.port && !raw.socksPort) s.socksPort = Number(raw.port) || 10808;
    // v1.1: Mux + keep-warm become the default (Mux is switched off per server automatically when unsupported)
    if (raw && !raw.speedV2) { s.mux = true; s.keepWarm = true; s.speedV2 = 1; }
    delete s.port;
    if (s.mode === 'builtin' || s.mode === 'external') s.mode = 'proxy';
    s.rules = Array.isArray(s.rules) ? s.rules.map(normalizeRule) : [];
    s.dnsCustom = Array.isArray(s.dnsCustom) ? s.dnsCustom.filter((x) => x && x.id && Array.isArray(x.v4)) : [];
    for (const k of ['dnsRemote', 'dnsDirect']) {
      const old = LEGACY_DNS[s[k]];
      if (old && !s.dnsCustom.some((x) => x.id === old.id)) s.dnsCustom.push({ ...old });
    }
    const add = (domain, action) => {
      domain = cleanDomain(domain);
      if (domain && !s.rules.some((r) => r.type === 'domain' && r.value === domain)) s.rules.push(normalizeRule({ type: 'domain', value: domain, action }));
    };
    const list = (t) => [...new Set(String(t || '').split(/[\s,]+/).map(cleanDomain).filter(Boolean))];
    if (s.directList) list(s.directList).forEach((d) => add(d, 'direct'));
    if (s.proxyList) list(s.proxyList).forEach((d) => add(d, 'proxy'));
    if (s.routing === 'bypass-ir') { s.routing = 'bypass-country'; if (!s.country) s.country = 'ir'; }
    if (s.routing === 'bypass-country' && !/^[a-z]{2}$/i.test(s.country)) s.routing = 'all';
    delete s.directList; delete s.proxyList; delete s.bypass; delete s.webrtc; delete s.adHide;
    return s;
  }

  function normalizeFirewall(raw) {
    const f = { ...DEFAULT_FIREWALL, ...(raw || {}) };
    for (const k of ['ips', 'apps', 'ports', 'ksApps']) f[k] = Array.isArray(f[k]) ? f[k] : [];
    return f;
  }

  const domainMatches = (host, d) => host === d || host.endsWith('.' + d);

  // ---- IP math (IPv4) for matching rules against live connections ----
  function ip4(s) {
    const p = String(s).split('.');
    if (p.length !== 4) return null;
    return ((+p[0] << 24) >>> 0) + (+p[1] << 16) + (+p[2] << 8) + +p[3];
  }
  function ipInRule(ip, v) {
    v = String(v).trim();
    if (v === ip) return true;
    if (v.includes('-')) {
      const [a, b] = v.split('-').map((x) => ip4(x.trim())); const x = ip4(ip);
      return a != null && b != null && x != null && x >= a && x <= b;
    }
    if (v.includes('/') && !v.includes(':')) {
      const [base, pf] = v.split('/'); const x = ip4(ip); const b = ip4(base); const n = Number(pf);
      if (x == null || b == null) return false;
      const mask = n === 0 ? 0 : (~0 << (32 - n)) >>> 0;
      return ((x & mask) >>> 0) === ((b & mask) >>> 0);
    }
    if (v.includes('/') && v.includes(':')) {
      // compare the textual prefix for common /32 /48 /64 cases
      const [base, pf] = v.split('/'); const groups = Math.floor(Number(pf) / 16);
      const norm = (a) => expand6(a).slice(0, groups).join(':');
      return ip.includes(':') && groups > 0 && norm(ip) === norm(base);
    }
    return false;
  }
  function expand6(a) {
    const [h, t] = String(a).split('::');
    const head = h ? h.split(':') : []; const tail = t ? t.split(':') : [];
    const mid = Array(Math.max(0, 8 - head.length - tail.length)).fill('0');
    return (t === undefined ? head : [...head, ...mid, ...tail]).map((x) => (x || '0').toLowerCase().replace(/^0+(?=.)/, ''));
  }

  // What V2Link would do with a connection: returns the matching rule or null.
  function ruleForConn(c, rules) {
    let best = null;
    for (const r of rules || []) {
      if (!r.enabled) continue;
      if (r.type === 'app' && c.n && (r.value.toLowerCase() === String(c.n).toLowerCase() || r.value.toLowerCase() === String(c.path || '').toLowerCase())) return r;
      if (r.type === 'ip' && c.ra && ipInRule(c.ra, r.value)) best = best || r;
      if (r.type === 'domain' && c.host && domainMatches(c.host, r.value) && (!best || best.type !== 'domain' || r.value.length > best.value.length)) best = r;
      if (r.type === 'geoip' && c.cc && r.value.toUpperCase() === c.cc) best = best || r;
    }
    return best;
  }

  function countryTlds(code) {
    const c = String(code || '').toLowerCase();
    if (!/^[a-z]{2}$/.test(c)) return [];
    return c === 'gb' ? ['uk', 'gb'] : [c];
  }

  // ---- formatting ----
  function bytes(n) {
    n = Number(n) || 0;
    if (n < 1024) return Math.round(n) + ' B';
    const u = ['KB', 'MB', 'GB', 'TB']; let i = -1;
    do { n /= 1024; i++; } while (n >= 1024 && i < u.length - 1);
    return n.toFixed(n < 10 ? 2 : n < 100 ? 1 : 0) + ' ' + u[i];
  }
  const speed = (n) => bytes(n) + '/s';
  function duration(ms) {
    const s = Math.max(0, Math.floor(ms / 1000));
    const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), sec = s % 60;
    return (h ? h + ':' : '') + String(m).padStart(h ? 2 : 1, '0') + ':' + String(sec).padStart(2, '0');
  }

  const regionName = (() => {
    try { const d = new Intl.DisplayNames([(root.V2I18n && root.V2I18n.lang) || 'en', 'en'], { type: 'region' }); return (c) => { try { return d.of(String(c).toUpperCase()); } catch (e) { return c; } }; }
    catch (e) { return (c) => c; }
  })();

  const COUNTRIES = (() => {
    const out = [];
    const skip = new Set(['EU', 'EZ', 'UN', 'ZZ', 'QO', 'XA', 'XB', 'AA', 'XK']);
    for (let a = 65; a <= 90; a++) for (let b = 65; b <= 90; b++) {
      const code = String.fromCharCode(a, b);
      if (skip.has(code) || /^(Q[M-Z]|X[A-Z])$/.test(code)) continue;
      const name = regionName(code);
      if (!name || name === code || /unknown|pseudo/i.test(name)) continue;
      out.push([code.toLowerCase(), name]);
    }
    return out.sort((x, y) => x[1].localeCompare(y[1]));
  })();

  root.V2Common = {
    SITE_URL, DEFAULT_SETTINGS, DEFAULT_FIREWALL, DNS_PRESETS, dnsList, dnsFind, uid, cleanDomain, isValidDomain, isIp, isCidr, isRange, detectType,
    normalizeRule, normalizeSettings, normalizeFirewall, ruleForConn, ipInRule, domainMatches, countryTlds,
    bytes, speed, duration, regionName, COUNTRIES,
  };
})(typeof self !== 'undefined' ? self : globalThis);
