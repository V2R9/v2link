// Shared by background, popup and welcome page.
(function (root) {
  'use strict';

  const DEFAULT_SETTINGS = {
    mode: 'builtin',          // 'builtin' (Xray in V2Link for Windows) | 'external' (v2rayN, Nekoray…)
    port: 10808,
    routing: 'all',           // default for sites without a rule: 'all' | 'bypass-country' | 'selected'
    country: '',              // ISO 3166 code used by 'bypass-country', e.g. 'de'
    rules: [],                // [{ id, domain, action: 'proxy'|'direct'|'block', serverId? }]
    webrtc: true,
    adblock: true,
    adHide: false,            // hide leftover ad boxes (needs access to all sites)
    autoConnect: true,
    autoUpdate: true,
    theme: 'system',
    // anti-filtering (built-in engine)
    fragment: false,
    fragPackets: 'tlshello',
    fragLength: '100-200',
    fragInterval: '10-20',
    mux: false,
    muxConcurrency: 8,
    logLevel: 'warning',
    autoPool: 'all',          // servers used by "Auto · Best Server": 'all' | 'mine' | a subscription id
  };

  const HELPER_HOST = 'com.v2chrome.host';
  // Project website (downloads, help) and source code
  const SITE_URL = 'https://v2r9.github.io/v2link/';
  const DEV_URL = 'https://github.com/V2R9/v2link';

  function cleanDomain(d) {
    return String(d || '').trim().toLowerCase()
      .replace(/^[a-z]+:\/\//, '').replace(/[/:?#].*$/, '').replace(/^\*\./, '').replace(/^www\./, '').replace(/^\.+|\.+$/g, '');
  }

  function isValidDomain(d) {
    return /^([a-z0-9-]+\.)*[a-z0-9-]+$/i.test(d) && d.length <= 253;
  }

  function parseList(text) {
    return [...new Set(String(text || '').split(/[\s,]+/).map(cleanDomain).filter(Boolean))];
  }

  function siteHost(url) {
    try {
      const u = new URL(url);
      if (!/^https?:$/.test(u.protocol)) return '';
      return u.hostname.replace(/^www\./, '').toLowerCase();
    } catch (e) { return ''; }
  }

  const domainMatches = (host, d) => host === d || host.endsWith('.' + d);

  // Country-code top-level domains for an ISO country code (UK uses .uk as well as .gb).
  function countryTlds(code) {
    const c = String(code || '').toLowerCase();
    if (!/^[a-z]{2}$/.test(c)) return [];
    return c === 'gb' ? ['uk', 'gb'] : [c];
  }
  const inCountry = (host, s) => countryTlds(s.country).some((t) => host.endsWith('.' + t));

  // Most specific rule wins (longest matching domain).
  function ruleFor(host, rules) {
    let best = null;
    for (const r of rules || []) {
      if (domainMatches(host, r.domain) && (!best || r.domain.length > best.domain.length)) best = r;
    }
    return best;
  }

  // Upgrades v1/v2.0 settings (directList / proxyList / bypass) to rules.
  function normalizeSettings(raw) {
    const s = { ...DEFAULT_SETTINGS, ...(raw || {}) };
    s.rules = Array.isArray(s.rules) ? s.rules.slice() : [];
    const add = (domain, action) => {
      domain = cleanDomain(domain);
      if (domain && !s.rules.some((r) => r.domain === domain)) s.rules.push({ id: 'r' + Math.random().toString(36).slice(2, 10), domain, action });
    };
    if (s.directList) parseList(s.directList).forEach((d) => add(d, 'direct'));
    if (s.proxyList) parseList(s.proxyList).forEach((d) => add(d, 'proxy'));
    if (s.bypass) String(s.bypass).split(',').map((x) => x.trim())
      .filter((x) => x && !/^(localhost|127\.0\.0\.1|<local>)$/.test(x)).forEach((d) => add(d, 'direct'));
    if (s.routing === 'bypass-ir') { s.routing = 'bypass-country'; if (!s.country) s.country = 'ir'; }
    if (s.routing === 'bypass-country' && !countryTlds(s.country).length) s.routing = 'all';
    delete s.directList; delete s.proxyList; delete s.bypass;
    return s;
  }

  // 'proxy' | 'direct' | 'block' for a host (mirrors the PAC script + block rules)
  function routeFor(host, s) {
    const r = ruleFor(host, s.rules);
    if (r) return r.action;
    if (s.routing === 'bypass-country' && inCountry(host, s)) return 'direct';
    if (s.routing === 'selected') return 'direct';
    return 'proxy';
  }

  function buildPac(s) {
    const proxy = `SOCKS5 127.0.0.1:${Number(s.port)}`;
    const rules = (s.rules || []).filter((r) => r.action !== 'block')
      .map((r) => [r.domain, r.action === 'direct' ? 'D' : 'P'])
      .sort((a, b) => b[0].length - a[0].length);
    return `
var RULES = ${JSON.stringify(rules)};
var MODE = ${JSON.stringify(s.routing)};
var TLDS = ${JSON.stringify(s.routing === 'bypass-country' ? countryTlds(s.country) : [])};
var PROXY = "${proxy}";
function FindProxyForURL(url, host) {
  host = host.toLowerCase();
  if (isPlainHostName(host) || host === "localhost" || /\\.local$/.test(host) ||
      /^(127\\.|10\\.|192\\.168\\.|172\\.(1[6-9]|2\\d|3[01])\\.|169\\.254\\.|\\[?::1\\]?$|\\[?f[cd])/.test(host)) return "DIRECT";
  for (var i = 0; i < RULES.length; i++) {
    var d = RULES[i][0];
    if (host === d || host.slice(-d.length - 1) === "." + d) return RULES[i][1] === "D" ? "DIRECT" : PROXY;
  }
  for (var j = 0; j < TLDS.length; j++) { if (host.slice(-TLDS[j].length - 1) === "." + TLDS[j]) return "DIRECT"; }
  if (MODE === "selected") return "DIRECT";
  return PROXY;
}`;
  }

  // Match patterns for the URLs in pasted text (subscriptions, Outline ssconf keys).
  function originsFromText(text) {
    const out = new Set();
    for (const line of String(text || '').split(/\s+/)) {
      const m = /^(https?|ssconf):\/\/([^/:?#\s]+)/i.exec(line.trim());
      if (!m) continue;
      const scheme = m[1].toLowerCase() === 'http' ? 'http' : 'https';
      out.add(`${scheme}://${m[2].toLowerCase()}/*`);
    }
    return [...out];
  }

  function originsFromUrls(urls) {
    return originsFromText((urls || []).join('\n'));
  }

  root.V2Common = { SITE_URL,
    DEFAULT_SETTINGS, HELPER_HOST, DEV_URL,
    cleanDomain, isValidDomain, parseList, siteHost, ruleFor, routeFor, normalizeSettings, buildPac, countryTlds, originsFromText, originsFromUrls,
  };
  if (typeof module !== 'undefined' && module.exports) module.exports = root.V2Common;
})(typeof self !== 'undefined' ? self : globalThis);
