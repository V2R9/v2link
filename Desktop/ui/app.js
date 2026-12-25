// V2Link Desktop — UI logic
'use strict';
const { DEFAULT_SETTINGS, uid, cleanDomain, isValidDomain, isCidr, isRange, detectType, normalizeRule, normalizeSettings, normalizeFirewall,
  ruleForConn, ipInRule, countryTlds, bytes, speed, duration, regionName, COUNTRIES } = V2Common;

const $ = (id) => document.getElementById(id);
const $$ = (sel, el = document) => [...el.querySelectorAll(sel)];
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// =====================================================================
// Bridge to the Windows host
// =====================================================================
const pending = new Map();
let seq = 0;
const hasHost = !!(window.chrome && chrome.webview);
function api(cmd, args = {}) {
  if (!hasHost) return Promise.reject(new Error('Host not available'));
  const id = String(++seq);
  if (cmd === 'notify' || cmd === 'trayTip') args = { ...args, title: args.title && V2I18n.t(args.title), text: args.text && V2I18n.t(args.text) };
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject });
    chrome.webview.postMessage({ id, cmd, args });
  });
}
if (hasHost) {
  chrome.webview.addEventListener('message', (e) => {
    const m = e.data;
    if (m && m.event) { onHostEvent(m.event, m.data); return; }
    const p = m && pending.get(m.id);
    if (!p) return;
    pending.delete(m.id);
    if (m.ok) p.resolve(m.result); else p.reject(new Error(m.error || 'Failed'));
  });
}

// =====================================================================
// State
// =====================================================================
let state = { profiles: [], subs: [], activeId: null, settings: normalizeSettings({}), firewall: normalizeFirewall({}), latency: {}, sort: 'manual' };
const rt = {
  info: {}, connected: false, busy: false, since: null, mode: '', pid: 0,
  ip: null, loc: null, ping: null, serverIps: new Set(),
  stats: null, lastStats: null, lastStatsAt: 0, up: 0, down: 0, hist: [],
  conns: [], connsAt: 0, paused: false, sites: new Map(), icons: {}, rdns: {},
  netView: 'conns', netFilter: 'all', sortKey: null, sortAsc: false,
  editing: null, ruleDraft: null, logView: 'xray',
};

let saveTimer = null;
function save() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => api('save', { data: JSON.stringify(state) }).catch((e) => toast('Could not save: ' + e.message, 'err')), 250);
}

async function load() {
  try {
    const raw = await api('load');
    if (raw) {
      const j = JSON.parse(raw);
      state = { ...state, ...j };
    }
  } catch (e) { console.warn(e); }
  state.settings = normalizeSettings(state.settings);
  state.firewall = normalizeFirewall(state.firewall);
  state.profiles = Array.isArray(state.profiles) ? state.profiles : [];
  state.subs = Array.isArray(state.subs) ? state.subs : [];
  state.latency = state.latency || {};
}

// Subscriptions often carry notices disguised as servers (address 127.0.0.1): "days left", "update your app"…
const isNotice = (p) => !!p && !p.auto && /^(127\.|0\.0\.0\.0$|localhost$|::1?$)/i.test(String(p.address || '').trim());

// "Auto": a virtual server that is the fastest working one of a pool (all servers, my servers or one subscription)
function autoPool() {
  const from = S().autoPool || 'all';
  const lat = (p) => { const v = state.latency[p.id]; return v == null ? 5000 : v < 0 ? 9e9 : v; };
  return state.profiles.filter((p) => !isNotice(p)).filter((p) => from === 'all' || (from === 'mine' ? !p.subId : p.subId === from))
    .slice().sort((a, b) => lat(a) - lat(b)).slice(0, 24);
}
function autoProfile() {
  const pool = autoPool();
  return { id: 'auto', name: 'Auto · Best Server', protocol: 'auto', auto: true, pool, address: '', port: '', outbound: null };
}
const poolOf = (p) => (p ? (p.auto ? p.pool : p.none ? [] : [p]) : []);
// "No VPN": V2Link's DNS, block lists, rules and shared connections without any server
const NO_VPN = { id: 'direct', name: 'No VPN', protocol: 'none', none: true, address: '', port: '', outbound: null };
const activeProfile = () => (state.activeId === 'direct' ? NO_VPN : state.activeId === 'auto' ? (state.profiles.length ? autoProfile() : null) : state.profiles.find((p) => p.id === state.activeId) || null);
const S = () => state.settings;

// =====================================================================
// UI helpers
// =====================================================================
let toastTimer;
function toast(text, kind = '') {
  const t = $('toast');
  t.textContent = text;
  t.className = 'toast show ' + kind;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.className = 'toast ' + kind; }, 2600);
}

function confirmBox(title, text, { ok = 'OK', danger = false, cancel = 'Cancel' } = {}) {
  return new Promise((resolve) => {
    $('dlgTitle').textContent = title;
    $('dlgText').textContent = text || '';
    $('dlgYes').textContent = ok;
    $('dlgNo').textContent = cancel;
    $('dlgNo').classList.toggle('hidden', cancel === null);
    $('dlgYes').className = 'btn ' + (danger ? 'danger' : 'filled');
    const d = $('dialog');
    d.classList.add('open');
    const done = (v) => { d.classList.remove('open'); $('dlgYes').onclick = $('dlgNo').onclick = null; resolve(v); };
    $('dlgYes').onclick = () => done(true);
    $('dlgNo').onclick = () => done(false);
    setTimeout(() => $('dlgYes').focus(), 50);
  });
}

function seg(el, value) {
  let same = true;
  $$(':scope > button', el).forEach((b) => { const on = b.dataset.v === value; if (on !== b.classList.contains('active')) { same = false; b.classList.toggle('active', on); } });
  if (el.classList.contains('segmented') && (!same || !el.classList.contains('slid'))) slideThumb(el);
}
function onSeg(el, fn) { $$('button', el).forEach((b) => b.addEventListener('click', () => { seg(el, b.dataset.v); fn(b.dataset.v); })); }

// ---------- context menu ----------
const ICON = {
  block: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="m5.6 5.6 12.8 12.8"/></svg>',
  vpn: '<svg viewBox="0 0 24 24"><path d="M12 3 5 6v5c0 4.5 3 8.3 7 10 4-1.7 7-5.5 7-10V6l-7-3Z"/></svg>',
  direct: '<svg viewBox="0 0 24 24"><path d="M5 12h14M13 6l6 6-6 6"/></svg>',
  copy: '<svg viewBox="0 0 24 24"><rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V5a2 2 0 0 1 2-2h8"/></svg>',
  web: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/></svg>',
  folder: '<svg viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z"/></svg>',
  kill: '<svg viewBox="0 0 24 24"><path d="M18 6 6 18M6 6l12 12"/></svg>',
  fire: '<svg viewBox="0 0 24 24"><path d="M12 3 5 6v5c0 4.5 3 8.3 7 10 4-1.7 7-5.5 7-10V6l-7-3Z"/><path d="M9.5 9.5l5 5M14.5 9.5l-5 5"/></svg>',
  lock: '<svg viewBox="0 0 24 24"><rect x="4" y="10" width="16" height="11" rx="2.5"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/></svg>',
  unlock: '<svg viewBox="0 0 24 24"><rect x="4" y="10" width="16" height="11" rx="2.5"/><path d="M8 10V7a4 4 0 0 1 7.5-2"/></svg>',
  more: '<svg viewBox="0 0 24 24"><circle cx="5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="19" cy="12" r="1.2"/></svg>',
};
function showMenu(x, y, items) {
  const m = $('menu');
  m.innerHTML = '';
  for (const it of items) {
    if (it === '-') { m.appendChild(document.createElement('hr')); continue; }
    if (it.head) { const d = document.createElement('div'); d.className = 'menu-head'; d.textContent = it.head; m.appendChild(d); continue; }
    const b = document.createElement('button');
    b.innerHTML = (ICON[it.icon] || '') + `<span>${esc(it.label)}</span>`;
    if (it.danger) b.classList.add('danger');
    if (it.disabled) b.disabled = true;
    b.onclick = () => { hideMenu(); it.action(); };
    m.appendChild(b);
  }
  m.classList.remove('hidden');
  const r = m.getBoundingClientRect();
  m.style.left = Math.min(x, innerWidth - r.width - 8) + 'px';
  m.style.top = Math.min(y, innerHeight - r.height - 8) + 'px';
}
function hideMenu() { $('menu').classList.add('hidden'); }
document.addEventListener('mousedown', (e) => { if (!$('menu').contains(e.target)) hideMenu(); });
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') { hideMenu(); closeSheets(); } });
window.addEventListener('blur', hideMenu);

// ---------- sheets ----------
function openSheet(id) {
  $$('.sheet.open').forEach((s) => s.classList.remove('open'));
  $(id).classList.add('open');
  $('backdrop').classList.add('open');
}
function closeSheets() {
  $$('.sheet.open').forEach((s) => s.classList.remove('open'));
  $('backdrop').classList.remove('open');
}
$('backdrop').onclick = closeSheets;
$$('[data-close]').forEach((b) => b.addEventListener('click', closeSheets));

// ---------- navigation ----------
// Other scripts register what their page needs: pages.games = { show, hide }. go('firewall:log') opens a tab of a page.
const pages = {};
const NAV_OF = { logs: 'settings' };
function go(target) {
  const [page, tab] = String(target).split(':');
  const was = rt.page;
  $$('.page').forEach((p) => p.classList.toggle('active', p.dataset.page === page));
  $$('.side-nav button').forEach((b) => b.classList.toggle('active', b.dataset.go === (NAV_OF[page] || page)));
  markNav();
  rt.page = page;
  if (was !== page && pages[was] && pages[was].hide) pages[was].hide();
  if (page === 'network') { if (tab) rt.netView = tab; refreshConns(true); renderNetwork(); }
  if (page === 'home') { renderHome(); refreshConns(true); }
  if (page === 'logs') refreshLog();
  if (page === 'firewall') renderFirewall();
  if (page === 'settings') renderSettings();
  if (page === 'dns') renderDns(true);
  if (page === 'tools') renderTools();
  if (pages[page] && pages[page].show) pages[page].show(tab);
}
/** tabs inside a page: a segmented control plus [data-tab] blocks */
function pageTabs(page, segId, first, onTab) {
  const root = $$(`.page[data-page="${page}"]`)[0];
  const open = (v) => { const t = v || rt['tab_' + page] || first; rt['tab_' + page] = t; seg($(segId), t); $$('[data-tab]', root).forEach((x) => x.classList.toggle('hidden', x.dataset.tab !== t)); if (onTab) onTab(t); };
  $$('button', $(segId)).forEach((b) => b.addEventListener('click', () => open(b.dataset.v)));
  return open;
}
$$('[data-go]').forEach((b) => b.addEventListener('click', () => go(b.dataset.go)));
$('sideStatus').onclick = () => go('home');

// =====================================================================
// Theme
// =====================================================================
const mq = matchMedia('(prefers-color-scheme: dark)');
function applyTheme(t) {
  const dark = t === 'dark' || (t !== 'light' && mq.matches), r = document.documentElement;
  try { localStorage.setItem('v2link-theme', t); localStorage.setItem('v2link-accent', S().accent || 'silver'); localStorage.setItem('v2link-motion', S().motion || 'auto'); } catch (e) { /* ignore */ }
  r.setAttribute('data-theme', dark ? 'dark' : 'light');
  if (S().accent && S().accent !== 'silver') r.setAttribute('data-accent', S().accent); else r.removeAttribute('data-accent');
  if (S().motion === 'off') r.setAttribute('data-motion', 'off'); else r.removeAttribute('data-motion');
  api('theme', { dark }).catch(() => {});
  FX.themed(); if (worldMap) worldMap.colors();
  chart.draw();
}
mq.addEventListener('change', () => applyTheme(S().theme));

// =====================================================================
// Connect / disconnect
// =====================================================================
async function refreshDynamic(p) {
  if (!p.dynamicUrl) return;
  try {
    const body = await api('fetch', { url: p.dynamicUrl, proxyPort: 0 });
    const fresh = V2Parser.parseOutlineDynamic(body, p.name);
    Object.assign(p, { outbound: fresh.outbound, address: fresh.address, port: fresh.port });
    save();
  } catch (e) { console.warn('ssconf refresh failed', e); }
}

// Servers with allowInsecure: read the certificate they present now and pin it (Xray 26 has no allowInsecure)
async function fetchPins(p) {
  rt.pins = rt.pins || {};
  const obs = [...poolOf(p).map((m) => m.outbound), ...(S().rules || []).filter((r) => r.enabled !== false && r.action === 'proxy' && r.serverId)
    .map((r) => (state.profiles.find((x) => x.id === r.serverId) || {}).outbound)].filter(Boolean);
  await Promise.all(obs.map(async (ob) => {
    const k = V2Config.pinKey(ob);
    if (!k) return;
    const [host, port, sni] = k.split('|');
    try { rt.pins[k] = await api('certPin', { host, port: Number(port), sni }); }
    catch (e) { delete rt.pins[k]; console.warn('certPin', host, e.message); }
  }));
}

// servers that voice & games (UDP) may use besides the main one: one chosen server, or the candidates for "Best for Voice"
function udpProfiles() {
  const v = S().udpServer;
  if (!v || v === 'direct') return [];
  if (v === 'auto') return autoPool().slice(0, 12);
  const p = state.profiles.find((x) => x.id === v);
  return p ? [p] : [];
}

/** the connections of this PC first (Road.cs), then the core that dials through them */
async function startCore(p) {
  if (typeof linksPrepare === 'function') await linksPrepare();
  const q = running(p); rt.runKey = rt.roadKey; rt.runCfg = null; rt.names = {}; rt.gen = 1;
  rt.dnsVpn = (await namesDead(q)) ? 'start' : false; rt.dnsVpnKey = dnsKey();
  const a = startArgs(q), r = await api('start', a);
  rt.runCfg = JSON.parse(a.config); rt.runDns = dnsKey(); rt.runId = q.id;
  return r;
}
/**
 * Whole PC mode with name lookups outside the VPN: does anybody answer there? Many networks swallow these questions, and then
 * nothing would open although the VPN works. Tried before the start; without an answer they go through the VPN from the beginning.
 */
async function namesDead(q) {
  const s = S(); if (s.mode !== 'tun' || s.dnsViaVpn !== false || q.none) return false;
  const net = typeof linkMainId === 'function' ? linkMainId() : '', k = state.namesDead; if (k && k.net === net && Date.now() - k.at < 3 * 864e5) return true; // it was like that on this connection lately
  const a = V2Config.dnsAddrs(s, s.dnsRemote, true).filter((x) => /^[\d.]+$/.test(x)); if (!a.length) return false;
  const r = await api('dnsTest', { servers: a.map((addr, i) => ({ id: 'd' + i, addr, card: true })), domain: `v${Math.random().toString(36).slice(2, 9)}.example.com`, timeout: 1800 }).catch(() => null);
  const dead = !!r && a.every((x, i) => r['d' + i] && r['d' + i].error === 'No answer'); if (dead) { state.namesDead = { net, at: Date.now() }; save(); } return dead;
}
/** the server that carries the traffic: the chosen one, or the one that stands in for it while it doesn't answer (keep.js) */
const running = (p) => (rt.standIn && p && !p.auto && !p.none ? rt.standIn : p);

// ---------- changes that don't cut the connection ----------
// Rules, block lists, another server, another way to it: the running core takes them over. Open connections go on where they
// are, new ones follow the new settings at once. Only the mode, ports, DNS and Auto's group of servers need a new start.
const dnsKey = () => JSON.stringify(['dnsRemote', 'dnsDirect', 'dnsViaVpn', 'dnsEncrypted', 'dnsIpv6', 'dnsHosts', 'dnsCustom'].map((k) => S()[k]));
const coreOptions = () => ({ dnsVpn: rt.dnsVpn, hostIps: rt.hostIps || {}, pins: rt.pins || {}, lanSocks: rt.lanRunning ? lanPorts().socks : 0, udpPool: rt.udpPool, links: typeof linkArgs === 'function' ? linkArgs() : null, loop: rt.info.loop });
/** one after the other: two at the same moment would number their servers alike */
function applyLive(p, force) { const run = () => applyNow(p, force); return (rt.live = (rt.live || Promise.resolve()).then(run, run)); }
async function applyNow(p, force) {
  if (!rt.runCfg || rt.runDns !== dnsKey()) return false;
  const q = running(p), other = q.id !== rt.runId; if (!!q.auto !== !!rt.connPool) return false;
  const named = (S().rules || []).some((r) => r.enabled !== false && r.action === 'proxy' && r.serverId && !rt.runCfg.outbounds.some((o) => o.tag === 'srv-' + r.serverId));
  if (other) await Promise.all(poolOf(q).map((m) => refreshDynamic(m)));
  if (named || other) { await resolveServerHosts(q); await fetchPins(q); }
  let c, next;
  for (let k = 0; ; k++) {
    try { next = JSON.parse(JSON.stringify(V2Config.buildConfig(state, q.auto ? { ...q, pool: rt.connPool || q.pool } : q, coreOptions()))); c = V2Config.livePlan(rt.runCfg, next, rt.names || {}, (rt.gen || 1) + 1, force); } catch (e) { return false; }
    if (!c) return false;
    if (c.same) break;
    rt.gen = (rt.gen || 1) + 1; // also after a failed try: half of it may have arrived
    try { await api('reroute', { apiPort: apiPort(), routing: JSON.stringify({ routing: c.routing }), add: c.add.length ? JSON.stringify({ outbounds: c.add }) : '', remove: c.remove }); break; }
    catch (e) { if (k >= 2 || !rt.connected || !/dial|deadline|did not answer|existing tag/i.test(e.message)) throw e; await sleep(2500); } // the PC is busy: a moment later is better than cutting everything
  }
  if (!c.same) {
    rt.names = c.names;
    // new rules come with new balancers, which don't know the servers V2Link had picked
    if (rt.autoPick) for (const b of c.routing.balancers || []) if (b.tag === 'best' || b.tag === 's.best') await api('balancer', { apiPort: apiPort(), balancer: b.tag, target: (b.tag === 's.best' ? 's.' : '') + rt.autoPick.tag }).catch(() => {});
    if (rt.voicePick) await api('balancer', { apiPort: apiPort(), balancer: 'voice', target: rt.voicePick.tag }).catch(() => {});
    resolveServerIps(q);
  }
  rt.runCfg = next; rt.runKey = rt.roadKey; rt.runId = q.id;
  if (other) { rt.ip = rt.loc = rt.ping = null; render(); updateTray(); testConnection(true); }
  return true;
}
/** live when possible, with a new start otherwise */
async function renew(p) { try { if (await applyLive(p)) return { live: true, since: rt.since, pid: rt.pid, mode: rt.mode }; } catch (e) { console.warn('live change', e.message); } return startCore(p); }
function startArgs(p) {
  const s = S();
  rt.udpPool = s.udpServer === 'auto' ? udpProfiles() : [];
  rt.connPool = p.auto ? p.pool : null; // the servers behind auto-0, auto-1… in this connection's config
  const cfg = V2Config.buildConfig(state, p, coreOptions());
  rt.autoNames = p.auto ? p.pool.map((m) => m.name) : null; rt.autoNow = null; rt.autoPick = null; rt.voicePick = null;
  rt.benchAt = 0;
  return {
    config: JSON.stringify(cfg, null, 2), mode: s.mode, server: p.name,
    socksPort: s.socksPort, httpPort: s.httpPort, metricsPort: s.metricsPort, bypass: V2Config.bypassList(),
  };
}

async function connect() {
  if (rt.busy) return;
  const p = activeProfile();
  if (!p) { toast('Add a server first'); go('servers'); return; }
  if (!rt.info.xray) {
    if (await confirmBox('The engine is missing', 'V2Link needs Xray to connect. Download it from GitHub now (about 15 MB)?', { ok: 'Download' })) await downloadCore('all');
    return;
  }
  if (S().mode === 'tun' && !rt.info.admin) {
    if (await confirmBox('Whole PC mode needs administrator rights', 'V2Link restarts as administrator and connects again by itself.', { ok: 'Restart' })) elevate(true);
    return;
  }
  if (S().mode === 'tun' && !rt.info.wintun) {
    if (await confirmBox('Wintun driver is missing', 'TUN mode needs wintun.dll (from wintun.net, about 400 KB). Download it now?', { ok: 'Download' })) await downloadCore('wintun');
    return;
  }
  rt.busy = true; rt.standIn = null; hideAlert(); render();
  try {
    if (p.auto && !p.pool.length) throw new Error('No servers to choose from. Add servers, or pick another group for Auto.');
    if (isNotice(p)) throw new Error(`“${p.name}” is a message from your provider, not a server. Choose another server, or Auto · Best Server.`);
    for (const m of poolOf(p)) {
      await refreshDynamic(m);
      // unencrypted VLESS to a domain: resolve it now so Xray can reach it through its private alias
      const plain = S().allowPlainVless && V2Config.plainVlessAddress(m.outbound);
      if (plain && !/^[\d.]+$|:/.test(plain)) {
        const ips = await api('resolve', { host: plain }).catch(() => []);
        rt.hostIps = rt.hostIps || {};
        const v4 = (ips || []).find((x) => !x.includes(':'));
        if (v4 || (ips && ips[0])) rt.hostIps[plain] = v4 || ips[0];
      }
    }
    await resolveServerHosts(p);
    await fetchPins(p);
    const extraUdp = udpProfiles().filter((x) => !poolOf(p).includes(x));
    if (extraUdp.length) { const v = { auto: true, pool: extraUdp }; await resolveServerHosts(v); await fetchPins(v); }
    const r = await startCore(p);
    rt.connected = true; rt.since = r.since || Date.now(); rt.mode = r.mode; rt.pid = r.pid;
    rt.ip = null; rt.loc = null; rt.ping = null; rt.lastStats = null; chart.clear();
    state.wasConnected = true; save();
    resolveServerIps(p);
    setTimeout(() => afterConnect(p), 700);
    if (state.firewall.killSwitch) applyKillSwitch(true, true);
  } catch (e) {
    rt.connected = false;
    showAlert(e.message);
  } finally {
    rt.busy = false;
    render(); updateTray();
  }
}

async function disconnect(keepFlag) {
  if (rt.busy) return;
  rt.busy = true; render();
  try { await api('stop'); } catch (e) { toast(e.message, 'err'); }
  rt.connected = false; rt.since = null; rt.ip = null; rt.loc = null; rt.ping = null; rt.pid = 0;
  if (!keepFlag) { state.wasConnected = false; save(); }
  rt.busy = false;
  render(); updateTray();
}

let reconnectTimer = null;
function reconnectSoon() {
  if (!rt.connected) return;
  clearTimeout(reconnectTimer);
  reconnectTimer = setTimeout(async () => {
    if (!rt.connected || rt.busy) return;
    const p = activeProfile();
    if (!p) return;
    try { if (await applyLive(p)) return; } catch (e) { console.warn('live change', e.message); } // the core didn't take it: start it again
    if (!rt.connected || rt.busy) return;
    rt.busy = true; render();
    try {
      const r = await startCore(p);
      rt.connected = true; rt.since = r.since; rt.pid = r.pid; rt.mode = r.mode;
      resolveServerIps(p);
      hideAlert();
    } catch (e) { rt.connected = false; showAlert(e.message); }
    rt.busy = false; render(); updateTray();
  }, 500);
}

// Resolve every server name now, so Xray never has to ask Windows while connected (and can't loop into TUN).
// A filtered answer (10.10.34.x) means the server's name is blocked by DNS on this network.
// What was found is remembered: a server hardly ever moves, and on a bad line asking again could take longer than connecting.
async function resolveServerHosts(p) {
  rt.hostIps = rt.hostIps || {}; const known = (state.hostIps = state.hostIps || {}), now = Date.now();
  await Promise.all(V2Config.serverHosts(state, p).map((h) => {
    const k = known[h]; if (!k || now - k[1] > 12 * 3600e3) return lookUp(h);
    rt.hostIps[h] = k[0]; if (now - k[1] > 30 * 60e3) lookUp(h).catch(() => {}); return null; // checked again in the background
  }));
}
async function lookUp(h) {
  const good = (l) => { l = (l || []).filter((ip) => !/^(10\.|127\.|0\.|192\.168\.)/.test(ip)); return l.find((x) => !x.includes(':')) || l[0] || null; };
  // Windows first; when it hesitates or its answer is a fake one, public servers too (the network's own DNS may hide the server)
  const ask = () => api('dnsTest', { servers: [{ id: 'a', addr: 'https://1.1.1.1/dns-query' }, { id: 'b', addr: '8.8.8.8' }], domain: h, timeout: 4000 }).then((r) => good([...((r.a && !r.a.fake && r.a.ips) || []), ...((r.b && !r.b.fake && r.b.ips) || [])]));
  const ip = await new Promise((ok) => {
    let left = 2, asked = false; const one = (x) => { if (x) ok(x); else if (!--left) ok(null); else more(); }, more = () => { if (!asked) { asked = true; ask().then(one, () => one(null)); } };
    api('resolve', { host: h }).then(good).then(one, () => one(null)); setTimeout(more, 1200);
  });
  if (ip) { rt.hostIps[h] = ip; state.hostIps[h] = [ip, Date.now()]; save(); }
}
/** the server doesn't answer where it was: look its address up again next time */
const forgetHosts = (p) => { for (const h of V2Config.serverHosts(state, p)) if (state.hostIps) delete state.hostIps[h]; };

async function resolveServerIps(p) {
  rt.serverIps = new Set();
  const addrs = [...poolOf(p).map((m) => m.address), ...state.profiles.filter((x) => (S().rules || []).some((r) => r.serverId === x.id)).map((x) => x.address)].filter(Boolean);
  for (const a of addrs) {
    if (V2Common.isIp(a)) rt.serverIps.add(a);
    else try { (await api('resolve', { host: a })).forEach((ip) => rt.serverIps.add(ip)); } catch (e) { /* ignore */ }
  }
}

async function testConnection(quiet) {
  if (!rt.connected) return false;
  $('testBtn').classList.add('spin');
  let ok = false;
  try {
    const r = await api('realtest', { port: probePorts().vpn });
    rt.ip = r.ip; rt.loc = r.loc; rt.ping = r.ms;
    const used = running(activeProfile()); if (r.loc && used && !used.auto && (state.exits || {})[used.id] !== r.loc) { state.exits = { ...(state.exits || {}), [used.id]: r.loc }; save(); }
    ok = !!rt.ip;
    if (rt.ip) toast('Connected · ' + (regionName(r.loc) || r.loc || ''), 'ok');
  } catch (e) {
    rt.ip = null; rt.ping = -1;
    if (!quiet) toast('Connection test failed: ' + e.message, 'err');
  }
  $('testBtn').classList.remove('spin');
  renderHome();
  return ok;
}

// After connecting: test; if it fails while Mux is on, retry once without Mux and remember the result per server.
async function afterConnect(p) {
  const usedMux = !p.auto && !p.none && V2Config.muxActive(S(), p);
  const ok = await testConnection(usedMux); if (!ok) forgetHosts(p);
  if (!ok && usedMux && rt.connected && activeProfile() === p) {
    p.noMux = true;
    try {
      const r = await renew(p);
      rt.since = r.since || Date.now(); rt.pid = r.pid;
      await sleep(700);
      if (await testConnection(true)) { save(); toast('This server does not support Mux, so it is off for this server now', 'ok'); }
      else { p.noMux = false; save(); toast('The server is not answering', 'err'); }
    } catch (e) { p.noMux = false; showAlert(e.message); }
  }
  warmUp(true);
}

// Keep the tunnel warm: a tiny request every 30 s keeps the (Mux) connection to the server open,
// so the next search or page doesn't pay for a new handshake.
const WARM_URLS = ['https://www.google.com/generate_204', 'https://www.gstatic.com/generate_204', 'https://cp.cloudflare.com/generate_204'];
async function warmUp(all) {
  if (!rt.connected || rt.busy || S().keepWarm === false) return;
  const port = probePorts().vpn;
  const urls = all ? WARM_URLS : [WARM_URLS[(rt.warmN = ((rt.warmN || 0) + 1) % WARM_URLS.length)]];
  await Promise.all(urls.map((url) => api('fetch', { url, proxyPort: port }).catch(() => {})));
}
setInterval(() => warmUp(false), 30000);


function showAlert(msg) { const a = $('alert'); a.textContent = msg; a.classList.remove('hidden'); go('home'); }
function hideAlert() { $('alert').classList.add('hidden'); }

// =====================================================================
// Render: home + sidebar
// =====================================================================
function render() {
  renderHome();
  renderSide();
  renderServers();
  renderRules();
}

const MODE_TEXT = { proxy: 'Browsers and most apps use the VPN', tun: 'Every app on this PC uses the VPN', manual: '' };
const connLabel = () => (rt.busy ? (rt.connected ? 'Working…' : 'Connecting…') : rt.pausedUntil ? 'Paused' : rt.connected ? 'Connected' : 'Not connected');

function renderHome() {
  const s = S();
  const p = activeProfile();
  const power = $('power');
  power.classList.toggle('on', rt.connected && !rt.busy);
  power.classList.toggle('busy', rt.busy);
  $('powerText').textContent = rt.busy ? (rt.connected ? 'Working' : 'Connecting') : rt.pausedUntil ? 'Resume' : rt.connected ? 'Disconnect' : needsServer() ? 'Add a server' : 'Connect';
  const st = $('stateLabel');
  st.className = 'state' + (rt.connected && !rt.busy ? ' on' : '');
  st.textContent = connLabel();
  $('stateSub').textContent = rt.busy ? 'One moment' : rt.pausedUntil ? `The VPN comes back at ${new Date(rt.pausedUntil).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}. Click to resume now.` : rt.connected
    ? ((rt.mode || s.mode) === 'manual' ? `Apps you set to SOCKS5 127.0.0.1:${s.socksPort} or HTTP 127.0.0.1:${s.httpPort} use the VPN` : MODE_TEXT[rt.mode || s.mode])
    : (p ? 'Your own address is visible' : 'Add a server to start');
  seg($('modeSeg'), s.mode); seg($('modeSeg2'), s.mode);
  $('pauseVpn').classList.toggle('hidden', !rt.connected && !rt.pausedUntil);

  $('curName').textContent = p ? p.name : 'Choose a server';
  $('curAddr').textContent = !p ? 'No server selected' : p.auto
    ? (rt.connected && rt.autoNow ? `Now ${rt.autoNow.name} · ${rt.autoNow.text || rt.autoNow.delay + ' ms'}` : `Best of ${p.pool.length} servers`) : p.none ? 'Your own address, with V2Link’s DNS and block lists' : rt.standIn ? `Doesn’t answer. Using ${rt.standIn.name} until it’s back` : `${p.address}:${p.port}`;
  const tag = $('curTag');
  if (p && p.auto) { tag.className = 'tag auto'; tag.textContent = 'auto'; }
  else if (p && !p.none) { const k = p.kind === 'outline' ? 'outline' : p.protocol === 'shadowsocks' ? 'ss' : p.protocol; tag.className = 'tag ' + k; tag.textContent = k === 'shadowsocks' ? 'SS' : k; }
  else tag.className = 'tag hidden';
  $('curIcon').className = 'row-icon' + (rt.connected ? ' live' : '');

  $('vitals').classList.toggle('veil', !!s.hideIp && rt.connected);
  $('sIp').textContent = rt.connected ? (rt.ip || '…') : '—';
  $('sLoc').textContent = rt.connected ? (rt.loc ? regionName(rt.loc) : '…') : '—';
  const ping = rt.ping;
  const pe = $('sPing');
  pe.textContent = !rt.connected || ping == null ? '—' : ping < 0 ? 'Failed' : ping + ' ms';
  pe.className = 'v' + (ping == null || !rt.connected ? '' : ping < 0 ? ' bad' : ping < 400 ? ' good' : ping < 1000 ? ' mid' : ' bad');
  $('sTime').textContent = rt.connected && rt.since ? duration(Date.now() - rt.since) : '—';

  $$('.adblock').forEach((x) => { x.checked = !!s.adblock; });
  $$('.killswitch').forEach((x) => { x.checked = !!state.firewall.killSwitch; });
  $$('.routeSeg').forEach((x) => seg(x, s.routing));
  $$('.country-group').forEach((g) => g.classList.toggle('hidden', s.routing !== 'bypass-country'));
  $$('.country-select').forEach((sel) => {
    if (!sel.options.length) sel.innerHTML = '<option value="">Choose…</option>' + COUNTRIES.map(([c, n]) => `<option value="${c}">${esc(n)}</option>`).join('');
    sel.value = s.country || '';
  });
  $$('.country-tld').forEach((x) => { x.textContent = s.country ? countryTlds(s.country).map((t) => '.' + t).join(' ') + ' sites and ' + s.country.toUpperCase() + ' addresses' : ''; });
  $('routeNote').textContent = {
    all: 'Everything goes through the VPN unless a rule says otherwise.',
    'bypass-country': 'Sites and addresses of this country connect directly; everything else uses the VPN.',
    selected: 'Only what your VPN list names uses the VPN. Everything else connects directly.',
  }[s.routing];
  renderMap();
  renderBanners();
}

// The map shows where this PC is, where the VPN comes out, and the countries it talks to right now
let worldMap = null;
/** where this PC really is: asked without the VPN, remembered for a few days. Windows' region setting is often something else */
const homeCountry = () => (state.home && state.home.cc) || String(rt.info.region || '').toUpperCase() || null;
async function findHome() {
  if (rt.busy || (state.home && Date.now() - state.home.at < 3 * 864e5)) return;
  const r = await api('realtest', { port: rt.connected ? probePorts().direct : 0 }).catch(() => null);
  if (r && r.loc && !(rt.connected && r.ip === rt.ip)) { state.home = { cc: r.loc, at: Date.now() }; save(); renderMap(); }
}
/** the country the chosen server comes out in: what the last connection showed, otherwise where its address is registered */
function exitCountry() {
  const p = running(activeProfile()), known = (state.exits || {})[p ? p.id : '']; if (rt.connected && rt.loc) return rt.loc; if (known) return known;
  if (!p) return null; if (p.none) return homeCountry(); const a = String(p.address || ''); if (!V2Common.isIp(a)) return null;
  if (!rt.geo || !(a in rt.geo)) { rt.geo = { ...(rt.geo || {}), [a]: '' }; api('geo', { ips: [a] }).then((r) => { rt.geo = { ...rt.geo, ...r }; renderMap(); }).catch(() => {}); return null; }
  return /^[A-Z]{2}$/i.test(rt.geo[a]) ? rt.geo[a].toUpperCase() : null;
}
function renderMap() {
  if (!worldMap) return;
  const seen = new Map();
  for (const c of rt.conns) if (c.cc && c.cc !== 'LAN' && c.route !== 'listen' && c.route !== 'tunnel' && c.route !== 'local') { const kind = c.route === 'vpn' ? 'vpn' : 'direct', x = seen.get(c.cc + kind) || { cc: c.cc, kind, n: 0 }; x.n++; seen.set(c.cc + kind, x); }
  worldMap.set({ state: rt.busy ? 'busy' : rt.connected ? 'on' : 'off', from: homeCountry(), to: exitCountry(), ping: rt.connected ? rt.ping : null, others: [...seen.values()].sort((x, y) => y.n - x.n) });
}

function renderSide() {
  const el = $('sideStatus');
  el.className = 'side-status' + (rt.busy ? ' busy' : rt.connected ? ' on' : '');
  $('sideState').textContent = connLabel();
  const p = activeProfile();
  $('sideSub').textContent = rt.connected ? `↓ ${speed(rt.down)}  ↑ ${speed(rt.up)}` : (p ? p.name : 'No server');
  $('navServers').textContent = state.profiles.length || '';
  $('navRules').textContent = (S().rules || []).length || '';
  if (typeof guardBadge === 'function') guardBadge();
}

function renderBanners() {
  const b = [];
  if (rt.info && rt.info.xray === null) b.push(`<div class="banner"><div class="banner-text"><b>The engine is missing</b><span>V2Link needs Xray to connect. It comes from its official page on GitHub.</span></div><button class="btn filled" data-dl="all">Download</button></div>`);
  if (state.firewall.killSwitch && !rt.connected) b.push(`<div class="banner red"><div class="banner-text"><b>Kill switch is blocking the internet</b><span>Connect, or turn the kill switch off to browse without the VPN.</span></div><button class="btn filled" id="ksOffBtn">Turn off</button></div>`);
  if (typeof linkBanner === 'function') b.push(...linkBanner());
  if (typeof extraBanners === 'function') b.push(...extraBanners());
  $('banners').innerHTML = b.join('');
  if (typeof bindExtraBanners === 'function') bindExtraBanners();
  if ($('linkBoth')) { $('linkBoth').onclick = () => linkBoth(); $('linkNot').onclick = () => { LK().asked = linkPair(); save(); renderBanners(); }; }
  $$('[data-dl]', $('banners')).forEach((x) => { x.onclick = () => downloadCore(x.dataset.dl); });
  if ($('ksOffBtn')) $('ksOffBtn').onclick = () => applyKillSwitch(false);
}

/** a new user has nothing to connect to yet; the big button then leads to the first step */
const needsServer = () => !state.profiles.length && state.activeId !== 'direct';
$('power').onclick = () => (rt.connected ? disconnect() : needsServer() ? openAdd() : connect());
$('testBtn').onclick = testConnection;
onSeg($('modeSeg'), (v) => setMode(v));
onSeg($('modeSeg2'), (v) => setMode(v));
async function setMode(v) {
  if (v === S().mode) return;
  if (v === 'tun' && !rt.info.admin) {
    seg($('modeSeg'), S().mode); seg($('modeSeg2'), S().mode);
    if (await confirmBox('Whole PC mode needs administrator rights', 'V2Link restarts as administrator and switches over.', { ok: 'Restart' })) { S().mode = 'tun'; save(); elevate(rt.connected); }
    return;
  }
  saveSettings({ mode: v });
}
$$('.routeSeg').forEach((el) => onSeg(el, (v) => {
  if (v === 'bypass-country' && !S().country) {
    const guess = (navigator.language || '').split('-')[1];
    const ok = (c) => c && COUNTRIES.some(([x]) => x === c);
    const c = [rt.info.region, (guess || '').toLowerCase()].find(ok);
    saveSettings({ routing: v, country: c || '' });
  } else saveSettings({ routing: v });
}));
$$('.country-select').forEach((el) => el.addEventListener('change', () => { if (el.value) { saveSettings({ country: el.value }); renderQuickAdd(); } }));
$$('.adblock').forEach((el) => el.addEventListener('change', () => saveSettings({ adblock: el.checked })));
$$('.killswitch').forEach((el) => el.addEventListener('change', () => applyKillSwitch(el.checked)));

const NO_RECONNECT = new Set(['failover', 'accent', 'motion', 'hideIp', 'autoUnknown', 'speedV2', 'autoConnect', 'autoUpdate', 'closeToTray', 'minimizeToTray', 'keepWarm', 'theme', 'monitorEvery', 'hotkey', 'browserHost', 'autoCheckUpdate', 'lang']);
function saveSettings(patch) {
  Object.assign(state.settings, patch);
  save();
  render();
  if (Object.keys(patch).some((k) => !NO_RECONNECT.has(k))) reconnectSoon();
  if ('closeToTray' in patch || 'minimizeToTray' in patch) updateTray();
}

// =====================================================================
// Traffic stats + chart
// =====================================================================
const plainTag = (k) => String(k).replace(/~\d+$/, ''); // "proxy~3" is the third server this session
const isVpnTag = (k) => k === 'proxy' || k.startsWith('s.') || k.startsWith('srv-') || k.startsWith('auto-') || k.startsWith('udp-');
async function pollStats() {
  if (!rt.connected) { rt.up = rt.down = 0; return; }
  let st;
  try { st = await api('stats'); } catch (e) { return; }
  if (!st) return;
  const now = performance.now();
  const sum = (obj, pred, key) => Object.entries(obj || {}).filter(([k]) => pred(plainTag(k))).reduce((a, [, v]) => a + (v[key] || 0), 0);
  const inb = (k) => k !== 'api' && k !== 'metrics';
  const cur = {
    up: sum(st.inbound, inb, 'uplink'), down: sum(st.inbound, inb, 'downlink'),
    vpnUp: sum(st.outbound, isVpnTag, 'uplink'), vpnDown: sum(st.outbound, isVpnTag, 'downlink'),
    directUp: sum(st.outbound, (k) => k === 'direct', 'uplink'), directDown: sum(st.outbound, (k) => k === 'direct', 'downlink'),
  };
  if (rt.lastStats && cur.up >= rt.lastStats.up) {
    const dt = (now - rt.lastStatsAt) / 1000;
    rt.up = Math.max(0, (cur.up - rt.lastStats.up) / dt);
    rt.down = Math.max(0, (cur.down - rt.lastStats.down) / dt);
  }
  rt.lastStats = cur; rt.lastStatsAt = now; rt.stats = cur;
  if (rt.autoNames && st.observatory && !rt.autoPick) {
    const best = Object.values(st.observatory).filter((o) => o && o.alive && /^auto-\d+$/.test(o.outbound_tag || ''))
      .sort((a, b) => a.delay - b.delay)[0];
    const now2 = best ? { name: rt.autoNames[+best.outbound_tag.slice(5)] || best.outbound_tag, delay: best.delay } : null;
    if (JSON.stringify(now2) !== JSON.stringify(rt.autoNow)) { rt.autoNow = now2; renderHome(); }
  }
  chart.push([rt.down, rt.up]);
  if (worldMap) worldMap.set({ flow: [rt.down, rt.up] });
  countTo($('tDown'), rt.down, speed); countTo($('tUp'), rt.up, speed);
  $('tDownT').textContent = bytes(cur.down) + ' in total'; $('tUpT').textContent = bytes(cur.up) + ' in total';
  const viaVpn = cur.vpnUp + cur.vpnDown, viaDirect = cur.directUp + cur.directDown;
  $('tSplit').innerHTML = `<span>VPN <b>${bytes(viaVpn)}</b></span><span class="mix"><i style="width:${viaVpn + viaDirect ? Math.round(viaVpn / (viaVpn + viaDirect) * 100) : 0}%"></i></span><span>Direct <b>${bytes(viaDirect)}</b></span>`;
  if (rt.onStats) rt.onStats(st);
  // live speeds in the tray tooltip (every ~2 s)
  if (!rt.tipAt || now - rt.tipAt > 1900) {
    rt.tipAt = now;
    api('trayTip', { text: `↓ ${speed(rt.down)}   ↑ ${speed(rt.up)}\nThis session ${bytes(cur.up + cur.down)}` }).catch(() => {});
  }
}
const chart = new LiveChart($('chart'), { size: 90, floor: 32 * 1024, format: speed, lines: [{ name: 'download', color: '--down' }, { name: 'upload', color: '--up' }] });

// =====================================================================
// Servers
// =====================================================================
function sortedProfiles(list) {
  const s = state.sort || 'manual';
  if (s === 'name') return list.slice().sort((a, b) => a.name.localeCompare(b.name));
  if (s === 'latency') {
    const v = (p) => { const l = state.latency[p.id]; return l == null ? 1e9 : l < 0 ? 1e8 : l; };
    return list.slice().sort((a, b) => v(a) - v(b));
  }
  if (s === 'speed' && state.bench) { const place = new Map(benchRank(list, state.bench.res || {}).map((p, i) => [p.id, i])); return list.slice().sort((a, b) => (place.get(a.id) ?? 1e6) - (place.get(b.id) ?? 1e6)); }
  return list;
}
/** what the last test of all servers said, for the list */
function speedText(p) { const r = state.bench && state.bench.res && state.bench.res[p.id]; if (rt.bench && rt.bench.busy.has(p.id)) return 'testing…'; return r && (r.down || r.up) ? [r.down && `↓ ${fmtMbps(r.down.mbps)}`, r.up && `↑ ${fmtMbps(r.up.mbps)}`].filter(Boolean).join('  ') : ''; }

function renderServers() {
  const q = $('search').value.trim().toLowerCase();
  seg($('sortSeg'), state.sort || 'manual');
  const box = $('serverGroups');
  if (!state.profiles.length) {
    box.innerHTML = `<div class="empty"><svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/></svg>
      <b>No Servers</b>Add a server link, a subscription or an Outline key.<br><button class="btn filled" id="emptyAdd">Add Server</button></div>`;
    $('emptyAdd').onclick = openAdd;
    return;
  }
  const groups = [{ id: null, name: 'My servers' }, ...state.subs];
  let html = '';
  if (!q && state.profiles.length > 1) {
    const auto = state.activeId === 'auto';
    const from = S().autoPool || 'all';
    const opts = [['all', 'All servers'], ['mine', 'My servers'], ...state.subs.map((x) => [x.id, x.name])];
    html += `<div class="group"><div class="row server auto-row${auto ? ' active' : ''}${auto && rt.connected ? ' connected' : ''}" data-id="auto">
      <span class="check"><svg viewBox="0 0 24 24"><path d="m5 12 5 5 9-10"/></svg></span>
      <span class="row-main"><span class="row-title">Auto · Best Server</span><span class="row-sub">${auto && rt.connected && rt.autoNow ? `Using ${esc(rt.autoNow.name)} · ${esc(rt.autoNow.text || rt.autoNow.delay + ' ms')}` : ({ down: 'Uses the server with the fastest download', up: 'Uses the server with the fastest upload', voice: 'Uses the best server for voice and games' }[S().autoBy] || 'Uses the fastest server that works, and switches if it fails')}</span></span>
      <select class="inline-select" id="autoPool" title="Choose from">${opts.map(([v, n]) => `<option value="${esc(v)}"${v === from ? ' selected' : ''}>${esc(n)}</option>`).join('')}</select>
      <span class="tag auto">auto</span></div></div>`;
  }
  for (const g of groups) {
    const items = sortedProfiles(state.profiles.filter((p) => (p.subId || null) === g.id && (!q || p.name.toLowerCase().includes(q) || String(p.address).toLowerCase().includes(q))));
    if (!items.length && (g.id === null || q)) continue;
    const usage = g.id ? subUsageText(g) : '';
    const u = g.usage || {};
    const pct = u.total ? Math.min(100, Math.round(((u.upload || 0) + (u.download || 0)) / u.total * 100)) : 0;
    html += `<div class="group-head"><div class="section-label">${esc(g.name)}${g.id ? ` · ${items.length}` : ''}</div>${g.id ? `<button class="sub-del" data-subdel="${g.id}">Remove</button>` : ''}</div>`
      + (usage ? `<div class="sub-usage${pct >= 90 || /Expire[ds]/.test(usage) && u.expire * 1000 - Date.now() < 3 * 864e5 ? ' warn' : ''}"><span>${esc(usage)}</span>${u.total ? `<i style="--p:${pct}%"></i>` : ''}</div>` : '')
      + '<div class="group">';
    for (const p of items) {
      const active = p.id === state.activeId;
      const k = p.kind === 'outline' ? 'outline' : p.protocol === 'shadowsocks' ? 'ss' : p.protocol;
      const lat = state.latency[p.id];
      const latTxt = lat == null ? (isUdpServer(p) ? 'UDP' : '') : lat < 0 ? 'timeout' : lat + ' ms';
      const latCls = lat == null ? '' : lat < 0 ? 'bad' : lat < 300 ? 'good' : lat < 800 ? 'mid' : 'bad';
      html += `<div class="row server${active ? ' active' : ''}${active && rt.connected ? ' connected' : ''}" data-id="${p.id}">
        <span class="check"><svg viewBox="0 0 24 24"><path d="m5 12 5 5 9-10"/></svg></span>
        <span class="row-main"><span class="row-title">${esc(p.name)}</span><span class="row-sub">${esc(p.address)}:${esc(p.port)}</span></span>
        <span class="spd" title="Mbps in the last test">${speedText(p)}</span>
        <span class="tag ${k}">${k === 'shadowsocks' ? 'SS' : esc(k)}</span>
        <span class="lat ${latCls}">${latTxt}</span>
        <span class="server-actions">
          <button class="mini" data-act="ping" title="Test latency"><svg viewBox="0 0 24 24"><path d="M13 2 4 14h7l-1 8 9-12h-7l1-8Z"/></svg></button>
          <button class="mini" data-act="share" title="Copy share link"><svg viewBox="0 0 24 24"><rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V5a2 2 0 0 1 2-2h8"/></svg></button>
          <button class="mini" data-act="edit" title="Edit"><svg viewBox="0 0 24 24"><path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg></button>
          <button class="mini del" data-act="del" title="Delete"><svg viewBox="0 0 24 24"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3"/></svg></button>
        </span></div>`;
    }
    if (!items.length) html += '<div class="empty-row">No servers in this subscription.</div>';
    html += '</div>';
  }
  box.innerHTML = html || '<div class="empty-row">No matches.</div>';
  if ($('autoPool')) {
    $('autoPool').addEventListener('click', (e) => e.stopPropagation());
    $('autoPool').addEventListener('change', (e) => { saveSettings({ autoPool: e.target.value }); renderServers(); });
  }
  $$('.server', box).forEach((row) => {
    const id = row.dataset.id;
    if (id === 'auto') { row.addEventListener('click', () => selectServer('auto')); return; }
    row.addEventListener('click', (e) => {
      const act = e.target.closest('[data-act]');
      if (act) { e.stopPropagation(); serverAction(act.dataset.act, id); return; }
      selectServer(id);
    });
    row.addEventListener('dblclick', () => openEditor(id));
    row.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      showMenu(e.clientX, e.clientY, [
        { label: 'Connect', icon: 'vpn', action: () => { selectServer(id); if (!rt.connected) connect(); } },
        { label: 'Edit…', icon: 'more', action: () => openEditor(id) },
        { label: 'Copy Share Link', icon: 'copy', action: () => serverAction('share', id) },
        { label: 'Show QR Code', icon: 'copy', action: () => { const p = state.profiles.find((x) => x.id === id); if (p) showQr(p.name, V2Parser.toLink(p), 'Scan with V2Link or any V2Ray / Xray app on your phone.'); } },
        { label: 'Test Latency', icon: 'direct', action: () => serverAction('ping', id) },
        { label: 'Test Speed', icon: 'direct', action: () => { const p = state.profiles.find((x) => x.id === id); if (p) startBench([p]); } },
        '-',
        { label: 'Delete', icon: 'kill', danger: true, action: () => serverAction('del', id) },
      ]);
    });
  });
  $$('[data-subdel]', box).forEach((b) => b.addEventListener('click', () => removeSub(b.dataset.subdel)));
}

function selectServer(id) {
  if (state.activeId === id) return;
  state.activeId = id; rt.standIn = null; save();
  render(); updateTray();
  if (rt.connected) reconnectSoon();
}

async function serverAction(act, id) {
  const p = state.profiles.find((x) => x.id === id);
  if (!p) return;
  if (act === 'edit') openEditor(id);
  else if (act === 'share') { await api('copy', { text: V2Parser.toLink(p) }); toast('Link copied', 'ok'); }
  else if (act === 'ping') { await pingProfiles([p]); }
  else if (act === 'del') {
    if (!(await confirmBox('Delete server?', `“${p.name}” will be removed.`, { ok: 'Delete', danger: true }))) return;
    state.profiles = state.profiles.filter((x) => x.id !== id);
    if (state.activeId === id) { state.activeId = state.profiles[0]?.id || null; if (rt.connected) await disconnect(); }
    save(); render(); updateTray();
  }
}

// UDP-only servers (Hysteria2, WireGuard, mKCP) can't be measured with a TCP ping
const isUdpServer = (p) => { const ob = p.outbound || {}; return ['hysteria', 'wireguard'].includes(ob.protocol) || (ob.streamSettings && ob.streamSettings.network === 'kcp'); };
async function pingProfiles(list) {
  list = list.filter((p) => !isUdpServer(p));
  if (!list.length) return;
  $('pingAllBtn').classList.add('spin');
  try {
    const r = await api('tcping', { targets: list.map((p) => ({ id: p.id, host: p.address, port: Number(p.port) })), timeout: 3000 });
    Object.assign(state.latency, r);
    save(); renderServers();
  } catch (e) { toast(e.message, 'err'); }
  $('pingAllBtn').classList.remove('spin');
}
$('pingAllBtn').onclick = () => pingProfiles(state.profiles);
$('speedAllBtn').onclick = () => { go('tools:servers'); if (!rt.bench.running) startBench(); };
$('search').addEventListener('input', renderServers);
onSeg($('sortSeg'), (v) => { state.sort = v; save(); renderServers(); });

// ---------- subscriptions ----------
const subName = (url) => { try { return new URL(url).hostname; } catch (e) { return 'Subscription'; } };
async function fetchText(url) { return api('fetch', { url, proxyPort: rt.connected && S().mode !== 'tun' ? S().httpPort : 0 }); }
// a subscription with the usage/expiry/name headers most panels send (Marzban, 3x-ui, Hiddify, …)
async function fetchSub(url) {
  const r = await api('fetchSub', { url, proxyPort: rt.connected && S().mode !== 'tun' ? S().httpPort : 0 });
  const info = {};
  for (const part of String(r.userinfo || '').split(/[;,]/)) {
    const m = part.trim().match(/^(upload|download|total|expire)=(\d+)/i);
    if (m) info[m[1].toLowerCase()] = Number(m[2]);
  }
  let title = String(r.title || '').trim();
  if (/^base64:/i.test(title)) { try { title = decodeURIComponent(escape(atob(title.slice(7)))); } catch (e) { title = ''; } }
  return { body: r.body || '', usage: Object.keys(info).length ? info : null, title: title.slice(0, 60), interval: Number(r.interval) || 0, support: /^https?:\/\//.test(r.support || '') ? r.support : '' };
}
function applySubMeta(sub, f) {
  sub.usage = f.usage; if (f.title) sub.name = f.title; sub.interval = f.interval || 0; sub.support = f.support || '';
  // warn once when the plan is about to run out
  const u = f.usage;
  if (u) {
    const used = (u.upload || 0) + (u.download || 0);
    const low = (u.total && used / u.total > 0.9) || (u.expire && u.expire * 1000 - Date.now() < 3 * 864e5);
    if (low && sub.warnedAt !== new Date().toDateString()) {
      sub.warnedAt = new Date().toDateString();
      api('notify', { title: sub.name, text: subUsageText(sub) }).catch(() => {});
    }
  }
}
function subUsageText(sub) {
  const u = sub.usage;
  if (!u) return '';
  const used = (u.upload || 0) + (u.download || 0);
  const parts = [u.total ? `${bytes(used)} of ${bytes(u.total)} used` : `${bytes(used)} used`];
  if (u.expire) {
    const days = Math.ceil((u.expire * 1000 - Date.now()) / 864e5);
    parts.push(days < 0 ? 'Expired' : days === 0 ? 'Expires today' : days === 1 ? 'Expires tomorrow' : `Expires in ${days} days`);
  }
  return parts.join(' · ');
}

async function addSub(url) {
  if (state.subs.some((s) => s.url === url)) return updateSubs([url]);
  const f = await fetchSub(url);
  const parsed = V2Parser.parseInput(f.body);
  if (!parsed.profiles.length) throw new Error(parsed.errors[0] || 'Subscription is empty');
  const sub = { id: uid(), url, name: subName(url), updatedAt: Date.now() };
  applySubMeta(sub, f);
  for (const p of parsed.profiles) { p.id = uid(); p.subId = sub.id; }
  state.subs.push(sub);
  state.profiles.push(...parsed.profiles);
  if (!state.activeId) state.activeId = parsed.profiles[0].id;
  save();
  return { count: parsed.profiles.length, errors: parsed.errors };
}

async function updateSubs(onlyUrls) {
  let count = 0; const errors = [];
  for (const sub of state.subs) {
    if (onlyUrls && !onlyUrls.includes(sub.url)) continue;
    try {
      const f = await fetchSub(sub.url);
      const parsed = V2Parser.parseInput(f.body);
      if (!parsed.profiles.length) throw new Error('empty response');
      applySubMeta(sub, f);
      const old = state.profiles.filter((p) => p.subId === sub.id);
      const fresh = parsed.profiles.map((p) => {
        const prev = old.find((o) => (o.link && o.link === p.link) || o.name === p.name);
        return { ...p, id: prev?.id || uid(), subId: sub.id };
      });
      if (old.some((o) => o.id === state.activeId) && !fresh.some((f) => f.id === state.activeId)) state.activeId = fresh[0].id;
      state.profiles = [...state.profiles.filter((p) => p.subId !== sub.id), ...fresh];
      sub.updatedAt = Date.now();
      count += fresh.length;
    } catch (e) { errors.push(`${sub.name}: ${e.message}`); }
  }
  state.subsCheckedAt = Date.now();
  save(); render(); updateTray();
  return { count, errors };
}

async function updateSubsUi() {
  if (!state.subs.length) { toast('No subscriptions yet'); return; }
  $('updateSubsBtn').classList.add('spin');
  const r = await updateSubs();
  $('updateSubsBtn').classList.remove('spin');
  if (r.errors.length && !r.count) toast(r.errors[0], 'err');
  else toast(`Updated ${r.count} servers${r.errors.length ? ` · ${r.errors.length} failed` : ''}`, r.errors.length ? '' : 'ok');
  renderSettings();
}
$('updateSubsBtn').onclick = updateSubsUi;
$('updateSubsBtn2').onclick = updateSubsUi;

async function removeSub(id) {
  const sub = state.subs.find((s) => s.id === id);
  if (!sub || !(await confirmBox('Remove subscription?', `“${sub.name}” and its servers will be removed.`, { ok: 'Remove', danger: true }))) return;
  const wasActive = state.profiles.some((p) => p.subId === id && p.id === state.activeId);
  state.profiles = state.profiles.filter((p) => p.subId !== id);
  state.subs = state.subs.filter((s) => s.id !== id);
  if (wasActive) { state.activeId = state.profiles[0]?.id || null; if (rt.connected) await disconnect(); }
  save(); render(); updateTray();
}

// ---------- add sheet ----------
function openAdd() { $('importMsg').textContent = ''; $('importMsg').className = 'import-msg'; openSheet('addSheet'); setTimeout(() => $('input').focus(), 80); }
$('addBtn').onclick = openAdd;
$('pasteBtn').onclick = async () => { $('input').value = await api('clipboard'); };
$('fileBtn').onclick = async () => {
  const f = await api('pickFile', { filter: 'Config files|*.txt;*.json;*.conf;*.yaml|All files|*.*' });
  if (f && f.text != null) { if (!(await maybeRestore(f.text))) { $('input').value = f.text; importText(f.text); } }
};
$('sheetAdd').onclick = () => importText($('input').value);
$('manualBtn').onclick = () => openEditor(null);
const drop = $('drop');
drop.addEventListener('dragover', (e) => { e.preventDefault(); drop.classList.add('drag'); });
drop.addEventListener('dragleave', () => drop.classList.remove('drag'));
drop.addEventListener('drop', async (e) => {
  e.preventDefault(); drop.classList.remove('drag');
  for (const f of e.dataTransfer.files) {
    const text = await f.text();
    if (await maybeRestore(text)) return;
    $('input').value = text;
    importText(text);
  }
});

async function importText(text) {
  const msg = $('importMsg');
  text = String(text || '').trim();
  if (!text) { msg.className = 'import-msg err'; msg.textContent = 'Nothing to add.'; return; }
  if (await maybeRestore(text)) return;
  msg.className = 'import-msg'; msg.textContent = 'Working…';
  $('sheetAdd').disabled = true;
  const profiles = []; const errors = []; const plain = []; let subsAdded = 0;
  const isJson = /^[\[{]/.test(text);
  for (const line of isJson ? [text] : text.split(/\r?\n/)) {
    const l = line.trim();
    if (!l) continue;
    try {
      const ss = !isJson && V2Parser.ssconfToHttps(l);
      if (ss) {
        const p = V2Parser.parseOutlineDynamic(await fetchText(ss.url), ss.name);
        p.dynamicUrl = ss.url; p.link = l;
        profiles.push(p);
      } else if (!isJson && /^https?:\/\//i.test(l)) {
        const r = await addSub(l);
        subsAdded += r.count; errors.push(...(r.errors || []));
      } else plain.push(l);
    } catch (e) { errors.push(`${e.message} — ${l.slice(0, 36)}…`); }
  }
  if (plain.length) { const r = V2Parser.parseInput(plain.join('\n')); profiles.push(...r.profiles); errors.push(...r.errors); }
  if (profiles.length) {
    for (const p of profiles) p.id = uid();
    state.profiles.push(...profiles);
    if (!activeProfile()) state.activeId = profiles[0].id;
    save();
  }
  $('sheetAdd').disabled = false;
  const n = profiles.length + subsAdded;
  msg.className = 'import-msg ' + (n ? (errors.length ? 'warn' : 'ok') : 'err');
  msg.textContent = (n ? `Added ${n} server${n > 1 ? 's' : ''}.` : 'No servers were added.') + (errors.length ? '\n' + errors.slice(0, 5).join('\n') : '');
  render(); updateTray();
  if (n) {
    $('input').value = '';
    toast(`Added ${n} server${n > 1 ? 's' : ''}`, 'ok');
    if (!errors.length) setTimeout(() => { closeSheets(); go('servers'); }, 500);
  }
}

// ---------- server editor ----------
const FIELDS = ['name', 'protocol', 'address', 'port', 'id', 'flow', 'encryption', 'alterId', 'vmessSecurity', 'password', 'method', 'network', 'path', 'host',
  'serviceName', 'mode', 'headerType', 'seed', 'security', 'sni', 'fp', 'alpn', 'allowInsecure', 'pcs', 'pbk', 'sid', 'spx'];
function openEditor(id) {
  const p = id ? state.profiles.find((x) => x.id === id) : null;
  rt.editing = id;
  const f = p ? V2Parser.fieldsFromOutbound(p.outbound || {}) : { protocol: 'vless', network: 'tcp', security: 'reality', encryption: 'none', fp: 'chrome', method: 'chacha20-ietf-poly1305', mode: 'auto', headerType: 'none', vmessSecurity: 'auto', alterId: 0 };
  f.name = p ? p.name : '';
  for (const k of FIELDS) {
    const el = $('f_' + k);
    if (!el) continue;
    if (el.type === 'checkbox') el.checked = !!f[k];
    else el.value = f[k] ?? '';
  }
  $('edTitle').textContent = p ? 'Edit Server' : 'New Server';
  $('edActions').classList.toggle('hidden', !p);
  $('edDynamic').classList.toggle('hidden', !p?.dynamicUrl);
  $$('#serverSheet [data-lock]').forEach((el) => el.classList.toggle('locked', !!p?.dynamicUrl));
  $('edPingVal').textContent = '';
  $('edJsonText').value = JSON.stringify(p ? p.outbound : V2Parser.outboundFromFields(collectFields()), null, 2);
  // Hysteria2 / WireGuard have no form fields: edit them as JSON so nothing is lost on save
  const jsonOnly = !!(p && ['hysteria', 'wireguard'].includes((p.outbound || {}).protocol));
  $('edView').querySelector('[data-v="form"]').classList.toggle('hidden', jsonOnly);
  seg($('edView'), jsonOnly ? 'json' : 'form');
  $('edForm').classList.toggle('hidden', jsonOnly); $('edJson').classList.toggle('hidden', !jsonOnly);
  updateEditorVisibility();
  openSheet('serverSheet');
}
function collectFields() {
  const f = {};
  for (const k of FIELDS) { const el = $('f_' + k); if (el) f[k] = el.type === 'checkbox' ? el.checked : el.value.trim(); }
  return f;
}
function updateEditorVisibility() {
  const proto = $('f_protocol').value, net = $('f_network').value, sec = $('f_security').value;
  $$('#serverSheet [data-p]').forEach((el) => el.classList.toggle('hidden', !el.dataset.p.split(' ').includes(proto)));
  $('edTransport').classList.toggle('hidden', proto === 'shadowsocks');
  $$('#serverSheet [data-n]').forEach((el) => {
    let show = el.dataset.n.split(' ').includes(net);
    if (net === 'tcp' && (el.querySelector('#f_path') || el.querySelector('#f_host'))) show = $('f_headerType').value === 'http';
    el.classList.toggle('hidden', !show);
  });
  $$('#serverSheet [data-s]').forEach((el) => el.classList.toggle('hidden', !el.dataset.s.split(' ').includes(sec)));
}
['f_protocol', 'f_network', 'f_security', 'f_headerType'].forEach((id) => $(id).addEventListener('change', updateEditorVisibility));
onSeg($('edView'), (v) => {
  if (v === 'json') { try { $('edJsonText').value = JSON.stringify(V2Parser.outboundFromFields(collectFields(), rt.editing ? state.profiles.find((x) => x.id === rt.editing)?.outbound : undefined), null, 2); } catch (e) { /* keep */ } }
  else {
    try {
      const ob = JSON.parse($('edJsonText').value);
      const f = V2Parser.fieldsFromOutbound(ob);
      for (const k of FIELDS) { if (k === 'name') continue; const el = $('f_' + k); if (el) { if (el.type === 'checkbox') el.checked = !!f[k]; else el.value = f[k] ?? ''; } }
      updateEditorVisibility();
    } catch (e) { toast('Invalid JSON', 'err'); }
  }
  $('edForm').classList.toggle('hidden', v !== 'form'); $('edJson').classList.toggle('hidden', v !== 'json');
});
$('edSave').onclick = () => {
  const old = rt.editing ? state.profiles.find((x) => x.id === rt.editing) : null;
  let outbound;
  const jsonMode = !$('edJson').classList.contains('hidden');
  const f = collectFields();
  try {
    if (old?.dynamicUrl && !jsonMode) outbound = old.outbound;
    else if (jsonMode) outbound = JSON.parse($('edJsonText').value);
    else {
      if (!f.address || !f.port) throw new Error('Address and port are required');
      if ((f.protocol === 'vless' || f.protocol === 'vmess') && !f.id) throw new Error('UUID is required');
      outbound = V2Parser.outboundFromFields(f, old?.outbound);
    }
  } catch (e) { toast(e.message, 'err'); return; }
  const fx = V2Parser.endpointOf(outbound);
  const p = old ? { ...old } : { id: uid() };
  Object.assign(p, { name: f.name || `${fx.address}:${fx.port}`, protocol: outbound.protocol === 'hysteria' ? 'hysteria2' : outbound.protocol, address: fx.address, port: fx.port, outbound });
  if (!p.dynamicUrl) p.link = V2Parser.toLink(p);
  if (old) state.profiles = state.profiles.map((x) => (x.id === p.id ? p : x));
  else { state.profiles.push(p); if (!state.activeId) state.activeId = p.id; }
  save(); closeSheets(); render(); updateTray();
  toast('Saved', 'ok');
  if (rt.connected && (p.id === state.activeId || state.activeId === 'auto')) reconnectSoon();
};
$('edCopy').onclick = async () => { const p = state.profiles.find((x) => x.id === rt.editing); if (p) { await api('copy', { text: V2Parser.toLink(p) }); toast('Link copied', 'ok'); } };
$('edPing').onclick = async () => {
  const p = state.profiles.find((x) => x.id === rt.editing); if (!p) return;
  if (isUdpServer(p)) { $('edPingVal').textContent = 'UDP server: connect to test it'; return; }
  $('edPingVal').textContent = '…';
  const r = await api('tcping', { targets: [{ id: p.id, host: p.address, port: Number(p.port) }] });
  state.latency[p.id] = r[p.id]; save();
  $('edPingVal').textContent = r[p.id] < 0 ? 'timeout' : r[p.id] + ' ms';
};
$('edDup').onclick = () => {
  const p = state.profiles.find((x) => x.id === rt.editing); if (!p) return;
  const c = JSON.parse(JSON.stringify(p)); c.id = uid(); c.name = p.name + ' copy'; delete c.subId;
  state.profiles.push(c); save(); closeSheets(); render(); toast('Duplicated', 'ok');
};
$('edDel').onclick = async () => { closeSheets(); await serverAction('del', rt.editing); };

// =====================================================================
// Routing rules
// =====================================================================
const TYPE_ICON = {
  domain: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/></svg>',
  ip: '<svg viewBox="0 0 24 24"><rect x="3" y="5" width="18" height="14" rx="2"/><path d="M7 9v6M11 9v6h2a2 2 0 0 0 0-4h-2"/></svg>',
  app: '<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="4"/><path d="M9 12h6"/></svg>',
  geosite: '<svg viewBox="0 0 24 24"><path d="M4 6h16M4 12h16M4 18h10"/></svg>',
  geoip: '<svg viewBox="0 0 24 24"><path d="M5 21V4"/><path d="M5 4h11l-2 4 2 4H5"/></svg>',
};
const TYPE_NAME = { domain: 'Website', ip: 'IP address', app: 'App', geosite: 'Site list', geoip: 'Country IPs' };
const GROUP_NAME = { domain: 'Websites', ip: 'IP Addresses', app: 'Apps', geosite: 'Site Lists', geoip: 'Countries & IP Lists' };
const ACTION_NAME = { proxy: 'VPN', direct: 'Direct', block: 'Block' };

function ruleLabel(r) {
  if (r.type === 'geoip') return (regionName(r.value) || r.value.toUpperCase()) + ' IPs';
  if (r.type === 'geosite') return 'geosite:' + r.value;
  return r.value;
}

// ---------- split tunneling: three lists of websites ----------
const LANES = [
  { action: 'proxy', cls: '', title: 'Through the VPN', sub: 'Always use the VPN', ph: 'youtube.com x.com', subApp: 'These apps always use the VPN', phApp: 'chrome.exe' },
  { action: 'direct', cls: 'green', title: 'Direct', sub: 'Skip the VPN and use your normal connection', ph: 'mybank.com localnews.com', subApp: 'These apps skip the VPN', phApp: 'steam.exe' },
  { action: 'block', cls: 'red', title: 'Blocked', sub: 'Never open these sites', ph: 'ads.example.com', subApp: 'No internet through V2Link', phApp: 'updater.exe' },
];
const SPLIT_NOTE = {
  domain: 'Type or paste one or more sites (separated by space, comma or new line) and press Enter. <b>example.com</b> also covers every subdomain; a bare ending like <b>de</b> covers every .de site. Drag a site to another list to move it, right-click for more.',
  app: 'Press <b>Choose…</b> to pick a running app or browse for a program, or type its file name (e.g. <b>telegram.exe</b>). Rules match the program file name. Drag an app to another list to move it. To block an app completely, even when V2Link is off, use the Firewall page.',
};
function addApps(action, list) {
  const rules = S().rules;
  let n = 0;
  for (const a of list) {
    let name = String(a.name || '').trim();
    if (!name) continue;
    if (!/\.exe$/i.test(name)) name += '.exe';
    const old = rules.find((r) => r.type === 'app' && r.value.toLowerCase() === name.toLowerCase());
    if (old) { old.action = action; old.enabled = true; if (a.path) old.path = a.path; if (action !== 'proxy') delete old.serverId; }
    else rules.push(normalizeRule({ type: 'app', value: name, path: a.path || undefined, action }));
    n++;
  }
  if (!n) return false;
  saveSettings({ rules });
  loadIcons(list.map((a) => a.path).filter(Boolean));
  toast(n === 1 ? `${list[0].name} → ${ACTION_NAME[action]}` : `${n} apps → ${ACTION_NAME[action]}`, 'ok');
  return true;
}
onSeg($('splitKind'), (v) => { rt.splitKind = v; renderSplit(); });
$('hintTun').onclick = () => setMode('tun');
async function setupTelegram() {
  try {
    await api('telegramProxy', { port: S().socksPort });
    toast(rt.connected ? 'In Telegram, press Enable to use V2Link' : 'In Telegram, press Enable. It works whenever V2Link is connected', 'ok');
  } catch (e) { toast(e.message, 'err'); }
}
$('hintTelegram').onclick = setupTelegram;
$('setTelegram').onclick = setupTelegram;
function addDomains(action, text) {
  const parts = String(text || '').split(/[\s,;]+/).map(cleanDomain).filter(Boolean);
  const bad = parts.filter((d) => !isValidDomain(d));
  const good = [...new Set(parts.filter(isValidDomain))];
  if (!good.length) { if (bad.length) toast('Not a valid site: ' + bad[0], 'err'); return false; }
  const rules = S().rules;
  for (const d of good) {
    const old = rules.find((r) => r.type === 'domain' && r.value === d);
    if (old) { old.action = action; old.enabled = true; if (action !== 'proxy') delete old.serverId; }
    else rules.push(normalizeRule({ type: 'domain', value: d, action }));
  }
  saveSettings({ rules });
  toast(good.length === 1 ? `${good[0]} → ${ACTION_NAME[action]}` : `${good.length} sites → ${ACTION_NAME[action]}`, 'ok');
  if (bad.length) setTimeout(() => toast('Skipped: ' + bad.slice(0, 3).join(', '), 'err'), 1800);
  return true;
}
function moveRule(id, action) {
  const r = S().rules.find((x) => x.id === id);
  if (!r || r.action === action) return;
  r.action = action; if (action !== 'proxy') delete r.serverId;
  saveSettings({ rules: S().rules });
  toast(`${ruleLabel(r)} → ${ACTION_NAME[action]}`, 'ok');
}
function renderSplit() {
  const box = $('splitGrid');
  if (!box) return;
  const kind = rt.splitKind || 'domain';
  const isApp = kind === 'app';
  seg($('splitKind'), kind);
  $('splitNote').innerHTML = SPLIT_NOTE[kind];
  $('appHint').classList.toggle('hidden', !isApp || S().mode === 'tun');
  const items0 = (S().rules || []).filter((r) => r.type === kind);
  if (isApp) loadIcons(items0.map((r) => r.path).filter(Boolean));
  const focused = document.activeElement && document.activeElement.dataset ? document.activeElement.dataset.add : null;
  const chip = (r) => isApp
    ? `<span class="dchip appchip${r.enabled === false ? ' off' : ''}" data-id="${r.id}" draggable="true" title="${esc(r.path || r.value)}">${appIcon(r.path, r.value)}<span>${esc(r.value)}</span><button data-del="${r.id}" aria-label="Remove">×</button></span>`
    : `<span class="dchip${r.enabled === false ? ' off' : ''}" data-id="${r.id}" draggable="true" title="${esc(r.value)} · drag it to another list, right-click for options"><span>${esc(r.value)}</span><button data-del="${r.id}" aria-label="Remove">×</button></span>`;
  box.innerHTML = LANES.map((l) => {
    const items = items0.filter((r) => r.action === l.action).sort((a, b) => a.value.localeCompare(b.value));
    return `<div class="lane ${l.cls}" data-lane="${l.action}">
      <div class="lane-head"><span class="lane-dot"></span><div><b>${l.title}</b><small>${isApp ? l.subApp : l.sub}</small></div><em>${items.length}</em></div>
      <div class="lane-add"><input type="text" spellcheck="false" autocomplete="off" placeholder="${isApp ? l.phApp : l.ph}" data-add="${l.action}">${isApp ? `<button class="btn tinted pick" data-pick="${l.action}">Choose…</button>` : `<button class="btn tinted" data-addbtn="${l.action}">Add</button>`}</div>
      <div class="lane-list">${items.length ? items.map(chip).join('') : `<span class="lane-empty">${isApp ? 'No apps yet' : 'No sites yet'}</span>`}</div>
    </div>`;
  }).join('');
  if (focused) { const i = $$(`[data-add="${focused}"]`, box)[0]; if (i) i.focus(); }
  const addTyped = (action, text) => isApp
    ? addApps(action, String(text || '').split(/[,;\n]+/).map((x) => ({ name: x.trim().split(/[\\/]/).pop() })).filter((x) => x.name))
    : addDomains(action, text);
  $$('[data-add]', box).forEach((inp) => {
    inp.addEventListener('keydown', (e) => { if (e.key === 'Enter' && addTyped(inp.dataset.add, inp.value)) inp.value = ''; });
    inp.addEventListener('paste', (e) => {
      const t = (e.clipboardData || window.clipboardData).getData('text');
      if (!isApp && /[\s,;]/.test(t.trim())) { e.preventDefault(); addDomains(inp.dataset.add, inp.value + ' ' + t); }
    });
  });
  $$('[data-addbtn]', box).forEach((b) => b.addEventListener('click', () => {
    const inp = $$(`[data-add="${b.dataset.addbtn}"]`, box)[0];
    if (addTyped(b.dataset.addbtn, inp.value)) inp.value = ''; else inp.focus();
  }));
  $$('[data-pick]', box).forEach((b) => b.addEventListener('click', () => {
    const action = b.dataset.pick;
    const inp = $$(`[data-add="${action}"]`, box)[0];
    if (inp.value.trim() && addTyped(action, inp.value)) { inp.value = ''; return; }
    pickApp(LANES.find((l) => l.action === action).title + ': Choose App', (app) => addApps(action, [app]));
  }));
  $$('[data-del]', box).forEach((b) => b.addEventListener('click', (e) => { e.stopPropagation(); deleteRule(b.dataset.del); }));
  $$('.dchip', box).forEach((c) => {
    c.addEventListener('click', () => openRule(c.dataset.id));
    c.addEventListener('dragstart', (e) => { e.dataTransfer.setData('text/rule', c.dataset.id); e.dataTransfer.effectAllowed = 'move'; });
    c.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      const r = S().rules.find((x) => x.id === c.dataset.id);
      if (!r) return;
      showMenu(e.clientX, e.clientY, [
        { head: r.value },
        ...LANES.filter((l) => l.action !== r.action).map((l) => ({ label: 'Move to ' + l.title, icon: l.action === 'block' ? 'block' : l.action === 'proxy' ? 'vpn' : 'direct', action: () => moveRule(r.id, l.action) })),
        { label: r.enabled === false ? 'Enable' : 'Disable', icon: 'pause', action: () => { r.enabled = r.enabled === false; saveSettings({ rules: S().rules }); } },
        { label: 'Copy', icon: 'copy', action: () => api('copy', { text: r.value }) },
        '-',
        { label: 'Remove', icon: 'kill', danger: true, action: () => deleteRule(r.id) },
      ]);
    });
  });
  $$('.lane', box).forEach((lane) => {
    lane.addEventListener('dragover', (e) => { if ([...e.dataTransfer.types].includes('text/rule')) { e.preventDefault(); lane.classList.add('over'); } });
    lane.addEventListener('dragleave', (e) => { if (!lane.contains(e.relatedTarget)) lane.classList.remove('over'); });
    lane.addEventListener('drop', (e) => { e.preventDefault(); lane.classList.remove('over'); moveRule(e.dataTransfer.getData('text/rule'), lane.dataset.lane); });
  });
}

function renderRules() {
  renderSplit();
  const q = $('ruleSearch').value.trim().toLowerCase();
  const f = rt.ruleFilter || 'all';
  seg($('ruleFilter'), f);
  const rules = (S().rules || []).filter((r) => (f === 'all' || r.action === f) && (!q || r.value.toLowerCase().includes(q)));
  const box = $('ruleGroups');
  if (!(S().rules || []).length) {
    box.innerHTML = `<div class="empty"><svg viewBox="0 0 24 24"><path d="M6 3v6a6 6 0 0 0 6 6h6"/><path d="m15 12 3 3-3 3"/><path d="M6 21v-6"/></svg>
      <b>No Rules</b>Send a website, IP, app or country through the VPN, directly, or block it.<br><button class="btn filled" id="emptyRule">Add Rule</button></div>`;
    $('emptyRule').onclick = () => openRule(null);
    return;
  }
  let html = '';
  for (const t of ['app', 'domain', 'ip', 'geosite', 'geoip']) {
    const items = rules.filter((r) => r.type === t).sort((a, b) => a.value.localeCompare(b.value));
    if (!items.length) continue;
    html += `<div class="section-label">${GROUP_NAME[t]} · ${items.length}</div><div class="group">`;
    for (const r of items) {
      const srv = r.action === 'proxy' && r.serverId ? state.profiles.find((p) => p.id === r.serverId) : null;
      const pillCls = r.action === 'proxy' ? (srv ? 'server' : 'proxy') : r.action;
      const ico = t === 'app' && rt.icons[r.path] ? `<img class="app-ico" src="${rt.icons[r.path]}">` : `<span class="type-ico ${t}">${TYPE_ICON[t]}</span>`;
      html += `<div class="row rule-row${r.enabled === false ? ' off' : ''}" data-id="${r.id}" style="cursor:pointer">${ico}
        <span class="row-main"><span class="row-title">${esc(ruleLabel(r))}</span>${t === 'app' && r.path ? `<span class="row-sub">${esc(r.path)}</span>` : ''}</span>
        <span class="pill ${pillCls}">${esc(srv ? srv.name : ACTION_NAME[r.action])}</span>
        <span class="switch" title="Enable / disable"><input type="checkbox" ${r.enabled !== false ? 'checked' : ''} data-toggle="${r.id}"><i></i></span></div>`;
    }
    html += '</div>';
  }
  box.innerHTML = html || '<div class="empty-row">No matching rules.</div>';
  loadIcons(rules.filter((r) => r.type === 'app' && r.path).map((r) => r.path));
  $$('.rule-row', box).forEach((row) => {
    row.addEventListener('click', (e) => { if (e.target.closest('.switch')) return; openRule(row.dataset.id); });
    row.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      const r = S().rules.find((x) => x.id === row.dataset.id);
      showMenu(e.clientX, e.clientY, [
        { head: ruleLabel(r) },
        ...['proxy', 'direct', 'block'].filter((a) => a !== r.action).map((a) => ({ label: 'Change to ' + ACTION_NAME[a], icon: a === 'block' ? 'block' : a === 'proxy' ? 'vpn' : 'direct', action: () => upsertRule({ ...r, action: a, serverId: undefined }) })),
        '-',
        { label: 'Delete Rule', icon: 'kill', danger: true, action: () => deleteRule(r.id) },
      ]);
    });
  });
  $$('[data-toggle]', box).forEach((cb) => cb.addEventListener('change', () => {
    const r = S().rules.find((x) => x.id === cb.dataset.toggle);
    if (r) { r.enabled = cb.checked; saveSettings({ rules: S().rules }); }
  }));
}
$('ruleSearch').addEventListener('input', renderRules);
onSeg($('ruleFilter'), (v) => { rt.ruleFilter = v; renderRules(); });

const PRESETS = [
  { label: 'My country → Direct', country: true },
  { label: 'Local network → Direct', rules: [{ type: 'geoip', value: 'private', action: 'direct' }] },
  { label: 'Telegram → VPN', rules: [{ type: 'geosite', value: 'telegram', action: 'proxy' }, { type: 'geoip', value: 'telegram', action: 'proxy' }, { type: 'app', value: 'telegram.exe', action: 'proxy' }] },
  { label: 'YouTube → VPN', rules: [{ type: 'geosite', value: 'youtube', action: 'proxy' }] },
  { label: 'Google → VPN', rules: [{ type: 'geosite', value: 'google', action: 'proxy' }] },
  { label: 'Instagram → VPN', rules: [{ type: 'geosite', value: 'instagram', action: 'proxy' }] },
  { label: 'X / Twitter → VPN', rules: [{ type: 'geosite', value: 'twitter', action: 'proxy' }] },
  { label: 'WhatsApp → VPN', rules: [{ type: 'geosite', value: 'whatsapp', action: 'proxy' }] },
  { label: 'ChatGPT → VPN', rules: [{ type: 'geosite', value: 'openai', action: 'proxy' }] },
  { label: 'GitHub → VPN', rules: [{ type: 'geosite', value: 'github', action: 'proxy' }] },
  { label: 'Discord → VPN', rules: [{ type: 'geosite', value: 'discord', action: 'proxy' }] },
  { label: 'Netflix → VPN', rules: [{ type: 'geosite', value: 'netflix', action: 'proxy' }] },
  { label: 'Spotify → VPN', rules: [{ type: 'geosite', value: 'spotify', action: 'proxy' }] },
  { label: 'TikTok → VPN', rules: [{ type: 'geosite', value: 'tiktok', action: 'proxy' }] },
  { label: 'Steam → Direct', rules: [{ type: 'geosite', value: 'steam', action: 'direct' }] },
  { label: 'Windows Update → Direct', rules: [{ type: 'domain', value: 'windowsupdate.com', action: 'direct' }, { type: 'domain', value: 'update.microsoft.com', action: 'direct' }, { type: 'domain', value: 'delivery.mp.microsoft.com', action: 'direct' }] },
  { label: 'Block adult sites', rules: [{ type: 'geosite', value: 'category-porn', action: 'block' }] },
  { label: 'Block ads & trackers', rules: [{ type: 'geosite', value: 'category-ads-all', action: 'block' }] },
];
function renderQuickAdd() {
  const home = S().country || rt.info.region || '';
  const label = (p) => p.country ? (home ? regionName(home) + ' → Direct' : p.label) : p.label;
  $('quickAdd').innerHTML = PRESETS.map((p, i) => `<button class="chip" data-preset="${i}">${esc(label(p))}</button>`).join('');
  $$('[data-preset]').forEach((b) => b.addEventListener('click', () => {
    const p = PRESETS[+b.dataset.preset];
    if (p.country && !home) { toast('Choose your country in Routing → Bypass Country first', 'err'); return; }
    const rules = p.country ? [...countryTlds(home).map((t) => ({ type: 'domain', value: t, action: 'direct' })), { type: 'geoip', value: home, action: 'direct' }] : p.rules;
    for (const r of rules) {
      const ex = S().rules.find((x) => x.type === r.type && x.value === r.value);
      if (ex) Object.assign(ex, { action: r.action, enabled: true });
      else S().rules.push(normalizeRule(r));
    }
    saveSettings({ rules: S().rules });
    toast('Added: ' + label(p), 'ok');
  }));
}

const RULE_HINTS = {
  domain: 'Example: instagram.com. Covers all its subdomains.',
  ip: 'Example: 1.2.3.4, 1.2.3.0/24 or 1.2.3.4-1.2.3.40',
  app: 'Program name such as telegram.exe, or choose a running app.',
  geosite: 'A category from geosite.dat, e.g. google, youtube, telegram, category-ads-all.',
  geoip: 'Two-letter country code (de, us, cn) or a list from geoip.dat such as telegram, cloudflare.',
};
function openRule(id, preset = {}) {
  const r = id ? S().rules.find((x) => x.id === id) : null;
  rt.ruleDraft = r ? { ...r } : normalizeRule({ type: preset.type || 'domain', value: preset.value || '', action: preset.action || 'proxy', path: preset.path });
  $('ruleTitle').textContent = r ? 'Edit Rule' : 'New Rule';
  $('ruleDelGroup').classList.toggle('hidden', !r);
  $('ruleValue').value = rt.ruleDraft.value;
  const sel = $('ruleServer');
  sel.innerHTML = '<option value="">Active server</option>' + state.profiles.map((p) => `<option value="${p.id}">${esc(p.name)}</option>`).join('');
  sel.value = rt.ruleDraft.serverId || '';
  syncRuleSheet();
  openSheet('ruleSheet');
  setTimeout(() => $('ruleValue').focus(), 80);
}
function syncRuleSheet() {
  const d = rt.ruleDraft;
  seg($('ruleType'), d.type); seg($('ruleAction'), d.action);
  $('ruleHint').textContent = RULE_HINTS[d.type];
  $('ruleValue').placeholder = { domain: 'example.com', ip: '1.2.3.0/24', app: 'telegram.exe', geosite: 'youtube', geoip: 'de' }[d.type];
  $('rulePickApp').classList.toggle('hidden', d.type !== 'app');
  $('ruleServerGroup').classList.toggle('hidden', d.action !== 'proxy' || state.profiles.length < 2);
}
onSeg($('ruleType'), (v) => { rt.ruleDraft.type = v; syncRuleSheet(); });
onSeg($('ruleAction'), (v) => { rt.ruleDraft.action = v; syncRuleSheet(); });
$('rulePickApp').onclick = () => pickApp('Choose App', (app) => { rt.ruleDraft.value = app.name; rt.ruleDraft.path = app.path; $('ruleValue').value = app.name; openSheet('ruleSheet'); }, () => openSheet('ruleSheet'));
$('ruleValue').addEventListener('keydown', (e) => { if (e.key === 'Enter') $('ruleSave').click(); });
$('ruleSave').onclick = () => {
  const d = rt.ruleDraft;
  let v = $('ruleValue').value.trim();
  if (d.type === 'domain') { v = cleanDomain(v); if (!isValidDomain(v)) return toast('Enter a valid domain', 'err'); }
  if (d.type === 'ip' && !(isCidr(v) || isRange(v))) return toast('Enter an IP, CIDR or range', 'err');
  if (d.type === 'app') { if (!v) return toast('Enter a program name', 'err'); if (!/\.exe$/i.test(v) && !v.includes('\\')) v += '.exe'; }
  if ((d.type === 'geosite' || d.type === 'geoip') && !/^[a-z0-9!@._-]+$/i.test(v.replace(/^geo(site|ip):/i, ''))) return toast('Enter a list name', 'err');
  d.value = v;
  d.serverId = d.action === 'proxy' ? ($('ruleServer').value || undefined) : undefined;
  upsertRule(normalizeRule(d));
  closeSheets();
};
$('ruleDel').onclick = () => { deleteRule(rt.ruleDraft.id); closeSheets(); };
$('addRuleBtn').onclick = () => openRule(null);

function upsertRule(r) {
  const rules = S().rules;
  const dup = rules.find((x) => x.id !== r.id && x.type === r.type && x.value.toLowerCase() === r.value.toLowerCase());
  if (dup) rules.splice(rules.indexOf(dup), 1);
  const i = rules.findIndex((x) => x.id === r.id);
  if (i >= 0) rules[i] = r; else rules.push(r);
  saveSettings({ rules });
  if (r.type === 'app' && r.path) loadIcons([r.path]);
  toast(`${ruleLabel(r)} → ${ACTION_NAME[r.action]}`, 'ok');
}
function deleteRule(id) {
  saveSettings({ rules: S().rules.filter((x) => x.id !== id) });
  toast('Rule deleted');
}

// =====================================================================
// App picker (running apps + browse)
// =====================================================================
let pickCb = null, pickCancel = null;
async function pickApp(title, cb, onCancel) {
  pickCb = cb; pickCancel = onCancel;
  $('pickTitle').textContent = title;
  $('pickSearch').value = '';
  openSheet('pickSheet');
  if (!rt.conns.length) await refreshConns(true);
  renderPick();
}
function renderPick() {
  const q = $('pickSearch').value.trim().toLowerCase();
  const apps = new Map();
  for (const c of rt.conns) {
    if (!c.path) continue;
    const k = c.path.toLowerCase();
    if (!apps.has(k)) apps.set(k, { name: c.n, path: c.path, count: 0 });
    apps.get(k).count++;
  }
  const list = [...apps.values()].filter((a) => !q || a.name.toLowerCase().includes(q) || a.path.toLowerCase().includes(q)).sort((a, b) => a.name.localeCompare(b.name));
  loadIcons(list.map((a) => a.path));
  $('pickList').innerHTML = list.map((a) => `<button class="row pick-row" data-path="${esc(a.path)}" data-name="${esc(a.name)}">${appIcon(a.path, a.name)}
    <span class="row-main"><span class="row-title">${esc(a.name)}</span><span class="row-sub">${esc(a.path)}</span></span><span class="row-value">${a.count}</span></button>`).join('')
    || '<div class="empty-row">No apps found. Use Browse… to pick a program.</div>';
  $$('.pick-row').forEach((b) => b.addEventListener('click', () => { const cb = pickCb; pickCb = null; closeSheets(); cb && cb({ name: b.dataset.name, path: b.dataset.path }); }));
}
$('pickSearch').addEventListener('input', renderPick);
$('pickBrowse').onclick = async () => {
  const f = await api('pickFile', { filter: 'Programs|*.exe|All files|*.*', text: false });
  if (!f) return;
  const cb = pickCb; pickCb = null; closeSheets();
  cb && cb({ name: f.name, path: f.path });
};

// =====================================================================
// Network monitor
// =====================================================================
const isLoop = (ip) => /^127\./.test(ip) || ip === '::1';
const TUN_ADDRS = new Set([V2Config.TUN_V4, V2Config.TUN_V6]);

function classify(c) {
  const s = S();
  const fw = state.firewall;
  if (c.s === 'LISTEN' || (c.p === 'UDP')) return 'listen';
  if (fw.apps.some((a) => a.enabled !== false && a.path && a.path.toLowerCase() === String(c.path).toLowerCase())) return 'blocked';
  if (c.ra && fw.ips.some((x) => x.enabled !== false && ipInRule(c.ra, x.value))) return 'blocked';
  if (rt.connected && c.pid === rt.pid) return rt.serverIps.has(c.ra) ? 'tunnel' : (isLoop(c.ra) ? 'local' : 'xdirect');
  if (isLoop(c.ra) || isLoop(c.la)) {
    if (rt.connected && (c.rp === s.socksPort || c.rp === s.httpPort)) return 'vpn';
    return 'local';
  }
  if (rt.connected && rt.mode === 'tun' && TUN_ADDRS.has(c.la)) return 'vpn';
  if (c.cc === 'LAN') return 'lan';
  return 'direct';
}
const ROUTE_LABEL = { vpn: ['VPN', 'vpn'], tunnel: ['Tunnel', 'tun'], xdirect: ['Direct (rule)', 'direct'], direct: ['Direct', 'direct'], blocked: ['Blocked', 'fw'], local: ['This PC', 'local'], lan: ['Local network', 'local'], listen: ['Listening', 'listen'] };

async function refreshConns(force) {
  if (rt.paused && !force) return;
  try {
    const list = await api('conns');
    rt.conns = list.filter((c) => c.pid !== 0 && c.s !== 'TIME_WAIT');
    rt.connsAt = Date.now();
    for (const c of rt.conns) c.route = classify(c);
  } catch (e) { return; }
  $('navConns').textContent = rt.conns.filter((c) => c.route !== 'listen' && c.route !== 'local').length || '';
  if (rt.page === 'network') renderNetwork();
  if (rt.page === 'home') renderActivity();
  // icons + reverse DNS for what is visible
  loadIcons([...new Set(rt.conns.map((c) => c.path).filter(Boolean))]);
}

async function loadIcons(paths) {
  const need = paths.filter((p) => p && !(p in rt.icons));
  if (!need.length) return;
  need.forEach((p) => { rt.icons[p] = ''; });
  try {
    const r = await api('icons', { paths: need.slice(0, 60) });
    Object.assign(rt.icons, r);
    if (rt.page === 'network') renderNetwork(true);
    if (rt.page === 'home') renderActivity();
    if (rt.page === 'rules') renderRules();
    if (rt.page === 'firewall') renderFirewall();
    if ($('pickSheet').classList.contains('open')) renderPick();
  } catch (e) { /* ignore */ }
}

let rdnsBusy = false;
async function loadRdns(ips) {
  if (rdnsBusy) return;
  const need = ips.filter((ip) => ip && !(ip in rt.rdns) && !isLoop(ip)).slice(0, 24);
  if (!need.length) return;
  rdnsBusy = true;
  need.forEach((ip) => { rt.rdns[ip] = ''; });
  try { Object.assign(rt.rdns, await api('rdns', { ips: need })); } catch (e) { /* ignore */ }
  rdnsBusy = false;
  if (rt.page === 'network' && rt.netView === 'conns') renderNetwork(true);
}

function appIcon(path, name) {
  const src = rt.icons[path];
  return src ? `<img class="app-ico" src="${src}" alt="">` : `<span class="app-ico ph">${esc((name || '?')[0].toUpperCase())}</span>`;
}
const ccBadge = (cc) => cc ? `<span class="cc ${cc === 'LAN' ? 'lan' : ''}" title="${esc(cc === 'LAN' ? 'Local network' : regionName(cc))}">${esc(cc)}</span>` : '';

function matchesFilter(c) {
  const f = rt.netFilter;
  if (f === 'vpn') return c.route === 'vpn' || c.route === 'tunnel';
  if (f === 'direct') return c.route === 'direct' || c.route === 'xdirect' || c.route === 'lan';
  if (f === 'blocked') return c.route === 'blocked';
  return true;
}
function matchesSearch(c, q) {
  if (!q) return true;
  return [c.n, c.path, c.ra, c.la, rt.rdns[c.ra], c.cc, c.cc && regionName(c.cc), String(c.rp), String(c.lp)].some((x) => x && String(x).toLowerCase().includes(q));
}

function th(key, label, cls = '') {
  const sorted = rt.sortKey === key;
  return `<th data-sort="${key}" class="${cls}${sorted ? ' sorted' + (rt.sortAsc ? ' asc' : '') : ''}">${label}</th>`;
}
function sortRows(rows, getters) {
  if (!rt.sortKey || !getters[rt.sortKey]) return rows;
  const g = getters[rt.sortKey];
  return rows.slice().sort((a, b) => {
    const x = g(a), y = g(b);
    const r = typeof x === 'number' && typeof y === 'number' ? x - y : String(x ?? '').localeCompare(String(y ?? ''));
    return rt.sortAsc ? r : -r;
  });
}

function renderNetwork(soft) {
  const q = $('netSearch').value.trim().toLowerCase();
  seg($('netView'), rt.netView); seg($('netFilter'), rt.netFilter);
  $('netFilter').classList.toggle('hidden', rt.netView === 'ports' || rt.netView === 'sites');
  const active = rt.conns.filter((c) => c.route !== 'listen');
  const ext = active.filter((c) => c.route !== 'local');
  const apps = new Set(ext.map((c) => c.path || c.n));
  const ccs = new Set(ext.map((c) => c.cc).filter((x) => x && x !== 'LAN'));
  const listening = rt.conns.filter((c) => c.route === 'listen' && !isLoop(c.la));
  const vpnN = ext.filter((c) => c.route === 'vpn' || c.route === 'tunnel').length;
  $('netSummary').innerHTML = `
    <div class="sum"><span class="k">Connections</span><b>${ext.length}</b><small>${vpnN} through V2Link</small></div>
    <div class="sum"><span class="k">Apps online</span><b>${apps.size}</b><small>${[...apps].slice(0, 3).map((a) => String(a).split('\\').pop()).join(', ')}</small></div>
    <div class="sum"><span class="k">Countries</span><b>${ccs.size}</b><small>${[...ccs].slice(0, 6).join(' ')}</small></div>
    <div class="sum"><span class="k">Open ports</span><b>${new Set(listening.map((c) => c.p + c.lp)).size}</b><small>reachable from the network</small></div>
    <div class="sum"><span class="k">Blocked</span><b>${state.firewall.ips.length + state.firewall.apps.length}</b><small>IPs and apps in Firewall</small></div>`;

  const t = $('netTable');
  const more = `<button class="more" data-more>${ICON.more}</button>`;
  if (rt.netView === 'conns') {
    let rows = ext.filter((c) => matchesFilter(c) && matchesSearch(c, q));
    rows = sortRows(rows, { app: (c) => c.n, remote: (c) => c.ra, cc: (c) => c.cc, port: (c) => c.rp, state: (c) => c.s, route: (c) => c.route });
    const shown = rows.slice(0, 500);
    loadRdns(shown.map((c) => c.ra));
    t.innerHTML = `<thead><tr>${th('app', 'App')}${th('remote', 'Remote Address')}${th('cc', 'Country')}${th('port', 'Port', 'num')}${th('state', 'State')}${th('route', 'Route')}<th></th></tr></thead><tbody>` +
      shown.map((c, i) => {
        const [lbl, cls] = ROUTE_LABEL[c.route] || ['—', 'direct'];
        const host = rt.rdns[c.ra];
        return `<tr data-i="${i}"><td><div class="appcell">${appIcon(c.path, c.n)}<span>${esc(c.n)}<br><span class="sub">PID ${c.pid}</span></span></div></td>
          <td class="mono">${esc(c.ra)}${host ? `<br><span class="sub">${esc(host)}</span>` : ''}</td><td>${ccBadge(c.cc)}</td><td class="num mono">${c.rp}</td>
          <td class="dim">${esc(c.p)} ${esc(c.s === 'ESTABLISHED' ? '' : c.s.toLowerCase())}</td><td><span class="pill ${cls}">${lbl}</span></td><td>${more}</td></tr>`;
      }).join('') + '</tbody>';
    t.__rows = shown;
    $('netNote').textContent = rows.length > 500 ? `Showing 500 of ${rows.length}.` :
      (rt.connected && rt.mode === 'proxy' ? 'In System Proxy mode, apps connect to V2Link on 127.0.0.1. Open the Sites tab to see where that traffic goes.' : '');
  } else if (rt.netView === 'apps') {
    const map = new Map();
    for (const c of ext) {
      const k = (c.path || c.n).toLowerCase();
      if (!map.has(k)) map.set(k, { n: c.n, path: c.path, pids: new Set(), total: 0, vpn: 0, direct: 0, blocked: 0, ccs: new Set(), ips: new Set() });
      const a = map.get(k);
      a.pids.add(c.pid); a.total++; if (c.cc && c.cc !== 'LAN') a.ccs.add(c.cc); a.ips.add(c.ra);
      if (c.route === 'vpn' || c.route === 'tunnel') a.vpn++; else if (c.route === 'blocked') a.blocked++; else a.direct++;
    }
    let rows = [...map.values()].filter((a) => matchesFilter({ route: a.blocked ? 'blocked' : a.vpn ? 'vpn' : 'direct' }) && (!q || a.n.toLowerCase().includes(q) || String(a.path).toLowerCase().includes(q)));
    rows = sortRows(rows, { app: (a) => a.n, total: (a) => a.total, vpn: (a) => a.vpn, direct: (a) => a.direct });
    if (!rt.sortKey) rows.sort((a, b) => b.total - a.total);
    const rule = (a) => S().rules.find((r) => r.type === 'app' && r.enabled !== false && r.value.toLowerCase() === a.n.toLowerCase());
    t.innerHTML = `<thead><tr>${th('app', 'App')}${th('total', 'Connections', 'num')}${th('vpn', 'VPN', 'num')}${th('direct', 'Direct', 'num')}<th>Countries</th><th>Rule</th><th></th></tr></thead><tbody>` +
      rows.map((a, i) => {
        const r = rule(a);
        const fwb = state.firewall.apps.some((x) => x.path && a.path && x.path.toLowerCase() === a.path.toLowerCase());
        return `<tr data-i="${i}"><td><div class="appcell">${appIcon(a.path, a.n)}<span>${esc(a.n)}<br><span class="sub">${esc(a.path || 'PID ' + [...a.pids].join(', '))}</span></span></div></td>
          <td class="num">${a.total}</td><td class="num">${a.vpn}</td><td class="num">${a.direct}</td><td>${[...a.ccs].slice(0, 6).map(ccBadge).join(' ')}</td>
          <td>${fwb ? '<span class="pill fw">Firewall block</span>' : r ? `<span class="pill ${r.action}">${ACTION_NAME[r.action]}</span>` : '<span class="sub">Default</span>'}</td><td>${more}</td></tr>`;
      }).join('') + '</tbody>';
    t.__rows = rows;
    $('netNote').textContent = 'App rules (VPN / Direct / Block) apply to traffic that goes through V2Link. Firewall blocks apply always.';
  } else if (rt.netView === 'sites') {
    let rows = [...rt.sites.values()].filter((x) => !q || x.host.includes(q) || [...x.apps].some((a) => a.toLowerCase().includes(q)));
    rows = sortRows(rows, { host: (x) => x.host, count: (x) => x.count, last: (x) => x.last, route: (x) => x.out });
    if (!rt.sortKey) rows.sort((a, b) => b.last - a.last);
    rows = rows.slice(0, 600);
    t.innerHTML = `<thead><tr>${th('host', 'Site / Address')}<th>App</th>${th('count', 'Requests', 'num')}${th('last', 'Last Seen')}${th('route', 'Route')}<th></th></tr></thead><tbody>` +
      rows.map((x, i) => {
        const [lbl, cls] = x.out === 'block' ? ['Blocked', 'fw'] : x.out === 'direct' ? ['Direct', 'direct'] : [/^(s\.)?(proxy|auto-\d+)$/.test(x.out) ? 'VPN' : /^srv-/.test(x.out) ? (state.profiles.find((p) => 'srv-' + p.id === x.out) || { name: x.out }).name : x.out, 'vpn'];
        return `<tr data-i="${i}"><td class="mono">${esc(x.host)}<span class="sub">:${esc(x.port)}</span></td><td class="dim">${esc([...x.apps].slice(0, 3).join(', '))}</td>
          <td class="num">${x.count}</td><td class="dim">${new Date(x.last).toLocaleTimeString()}</td><td><span class="pill ${cls}">${esc(lbl)}</span></td><td>${more}</td></tr>`;
      }).join('') + '</tbody>';
    t.__rows = rows;
    $('netNote').textContent = !S().accessLog ? 'Turn on Settings → Record Visited Sites to see sites here.' : rt.connected ? 'Every site and address that went through V2Link since you connected.' : 'Connect to see sites.';
  } else {
    const map = new Map();
    for (const c of rt.conns.filter((x) => x.route === 'listen')) {
      const k = c.p + ':' + c.lp + ':' + c.pid;
      if (!map.has(k)) map.set(k, { ...c, addrs: new Set() });
      map.get(k).addrs.add(c.la);
    }
    let rows = [...map.values()].filter((c) => !q || matchesSearch(c, q));
    rows = sortRows(rows, { port: (c) => c.lp, proto: (c) => c.p, app: (c) => c.n, scope: (c) => scope(c) });
    if (!rt.sortKey) rows.sort((a, b) => (scopeRank(a) - scopeRank(b)) || a.lp - b.lp);
    t.innerHTML = `<thead><tr>${th('port', 'Port', 'num')}${th('proto', 'Protocol')}${th('app', 'App')}<th>Address</th>${th('scope', 'Reachable From')}<th>Firewall</th><th></th></tr></thead><tbody>` +
      rows.map((c, i) => {
        const closed = state.firewall.ports.some((x) => x.enabled !== false && Number(x.port) === c.lp && (x.proto === 'ANY' || x.proto === c.p));
        const sc = scope(c);
        return `<tr data-i="${i}"><td class="num mono">${c.lp}</td><td class="dim">${c.p}</td><td><div class="appcell">${appIcon(c.path, c.n)}<span>${esc(c.n)}<br><span class="sub">PID ${c.pid}</span></span></div></td>
          <td class="mono dim">${esc([...c.addrs].join(', '))}</td><td>${sc === 'local' ? '<span class="pill local">This PC only</span>' : '<span class="pill listen">Network</span>'}</td>
          <td>${closed ? '<span class="pill fw">Closed</span>' : '<span class="sub">Open</span>'}</td><td>${more}</td></tr>`;
      }).join('') + '</tbody>';
    t.__rows = rows;
    $('netNote').textContent = 'Ports that programs on this PC are listening on. “Network” ports can be reached by other devices; close the ones you don’t need.';
  }
  $$('th[data-sort]', t).forEach((h) => h.addEventListener('click', () => {
    if (rt.sortKey === h.dataset.sort) rt.sortAsc = !rt.sortAsc; else { rt.sortKey = h.dataset.sort; rt.sortAsc = false; }
    renderNetwork();
  }));
  $$('tbody tr', t).forEach((tr) => {
    const open = (e) => { e.preventDefault(); rowMenu(t.__rows[+tr.dataset.i], e.clientX, e.clientY); };
    tr.addEventListener('contextmenu', open);
    tr.querySelector('[data-more]').addEventListener('click', open);
  });
}
const scope = (c) => ([...(c.addrs || [c.la])].every((a) => isLoop(a)) ? 'local' : 'network');
const scopeRank = (c) => (scope(c) === 'network' ? 0 : 1);

onSeg($('netView'), (v) => { rt.netView = v; rt.sortKey = null; renderNetwork(); });
onSeg($('netFilter'), (v) => { rt.netFilter = v; renderNetwork(); });
$('netSearch').addEventListener('input', () => renderNetwork());
$('refreshConns').onclick = () => refreshConns(true);
$('pauseBtn').onclick = () => {
  rt.paused = !rt.paused;
  $('pauseBtn').innerHTML = rt.paused ? '<svg viewBox="0 0 24 24"><path d="M7 4v16l13-8Z"/></svg>' : '<svg viewBox="0 0 24 24"><path d="M9 5v14M15 5v14"/></svg>';
  $('pauseBtn').title = rt.paused ? 'Resume live updates' : 'Pause live updates';
  toast(rt.paused ? 'Live updates paused' : 'Live updates resumed');
};

// ---------- row actions ----------
function rowMenu(x, cx, cy) {
  if (!x) return;
  const items = [];
  const admin = rt.info.admin;
  const ruleItems = (type, value, extra = {}) => [
    { label: 'Send through VPN', icon: 'vpn', action: () => upsertRule(normalizeRule({ type, value, action: 'proxy', ...extra })) },
    { label: 'Send Directly (bypass VPN)', icon: 'direct', action: () => upsertRule(normalizeRule({ type, value, action: 'direct', ...extra })) },
    { label: 'Block in V2Link', icon: 'block', action: () => upsertRule(normalizeRule({ type, value, action: 'block', ...extra })) },
  ];
  if (rt.netView === 'conns') {
    items.push({ head: `${x.n} → ${x.ra}:${x.rp}` });
    items.push(...ruleItems('ip', x.ra));
    items.push({ label: 'Block IP with Firewall (system-wide)' + (admin ? '' : ' · admin'), icon: 'fire', action: () => fwAddIp(x.ra, rt.rdns[x.ra] || x.n) });
    items.push('-');
    items.push({ label: `Block ${x.n} with Firewall` + (admin ? '' : ' · admin'), icon: 'fire', disabled: !x.path, action: () => fwAddApp(x.path) });
    items.push({ label: `Route ${x.n}…`, icon: 'more', action: () => openRule(null, { type: 'app', value: x.n, path: x.path }) });
    items.push('-');
    items.push({ label: 'Copy IP Address', icon: 'copy', action: () => copy(x.ra) });
    if (rt.rdns[x.ra]) items.push({ label: 'Copy Host Name', icon: 'copy', action: () => copy(rt.rdns[x.ra]) });
    items.push({ label: 'Look Up IP Online', icon: 'web', action: () => api('openUrl', { url: 'https://ipinfo.io/' + encodeURIComponent(x.ra) }) });
    items.push({ label: 'Show Program in Explorer', icon: 'folder', disabled: !x.path, action: () => api('reveal', { path: x.path }) });
    items.push({ label: 'End Process', icon: 'kill', danger: true, action: () => endProcess(x.pid, x.n) });
  } else if (rt.netView === 'apps') {
    items.push({ head: x.n });
    items.push(...ruleItems('app', x.n, { path: x.path }));
    items.push('-');
    items.push({ label: 'Block with Firewall (no internet at all)' + (admin ? '' : ' · admin'), icon: 'fire', disabled: !x.path, action: () => fwAddApp(x.path) });
    items.push({ label: 'Allow When Kill Switch Is On', icon: 'unlock', disabled: !x.path, action: () => ksAddApp(x.path) });
    items.push('-');
    items.push({ label: 'Show Connections', icon: 'more', action: () => { rt.netView = 'conns'; $('netSearch').value = x.n; renderNetwork(); } });
    items.push({ label: 'Show Program in Explorer', icon: 'folder', disabled: !x.path, action: () => api('reveal', { path: x.path }) });
    items.push({ label: 'Copy Path', icon: 'copy', disabled: !x.path, action: () => copy(x.path) });
    items.push({ label: 'End Process', icon: 'kill', danger: true, action: () => endProcess([...x.pids][0], x.n) });
  } else if (rt.netView === 'sites') {
    const ip = V2Common.isIp(x.host);
    const base = ip ? x.host : registrable(x.host);
    items.push({ head: x.host });
    items.push(...ruleItems(ip ? 'ip' : 'domain', base));
    if (!ip && base !== x.host) items.push({ label: `Only ${x.host}…`, icon: 'more', action: () => openRule(null, { type: 'domain', value: x.host }) });
    if (ip) items.push({ label: 'Block IP with Firewall (system-wide)' + (admin ? '' : ' · admin'), icon: 'fire', action: () => fwAddIp(x.host, '') });
    items.push('-');
    items.push({ label: 'Copy', icon: 'copy', action: () => copy(x.host) });
    if (!ip) items.push({ label: 'Open in Browser', icon: 'web', action: () => api('openUrl', { url: 'https://' + x.host }) });
  } else {
    const closed = state.firewall.ports.find((p) => Number(p.port) === x.lp && (p.proto === 'ANY' || p.proto === x.p));
    items.push({ head: `${x.p} port ${x.lp} · ${x.n}` });
    if (closed) items.push({ label: 'Open Port (remove firewall block)', icon: 'unlock', action: () => fwRemove('ports', closed.id) });
    else items.push({ label: 'Close Port with Firewall' + (admin ? '' : ' · admin'), icon: 'lock', action: () => fwAddPort(x.lp, x.p, x.n) });
    items.push({ label: `Block ${x.n} with Firewall`, icon: 'fire', disabled: !x.path, action: () => fwAddApp(x.path) });
    items.push('-');
    items.push({ label: 'Show Program in Explorer', icon: 'folder', disabled: !x.path, action: () => api('reveal', { path: x.path }) });
    items.push({ label: 'End Process', icon: 'kill', danger: true, action: () => endProcess(x.pid, x.n) });
  }
  showMenu(cx, cy, items);
}
function registrable(host) {
  const p = host.split('.');
  if (p.length <= 2) return host;
  const two = p.slice(-2).join('.');
  return /^(co|com|org|net|ac|gov|edu)\.[a-z]{2}$/.test(two) ? p.slice(-3).join('.') : two;
}
async function copy(text) { await api('copy', { text }); toast('Copied', 'ok'); }
async function endProcess(pid, name) {
  if (!(await confirmBox(`End ${name}?`, 'Unsaved work in this program will be lost.', { ok: 'End Process', danger: true }))) return;
  try { await api('endProcess', { pid }); toast(name + ' ended', 'ok'); setTimeout(() => refreshConns(true), 400); } catch (e) { toast(e.message, 'err'); }
}

// ---------- access log → Sites ----------
const ACCESS_RE = /^(\S+ \S+) from (?:(?:tcp|udp):)?\[?([^\]\s]+?)\]?:(\d+) accepted (?:(tcp|udp):)?(?:\/\/)?(.+):(\d+) \[(?:(\S+) (?:->|>>) )?(\S+)\]/;
async function pollAccess() {
  if (!rt.connected || !S().accessLog) return;
  let lines;
  try { lines = await api('access'); } catch (e) { return; }
  if (!lines || !lines.length) return;
  if (Date.now() - rt.connsAt > 1500) await refreshConns(true);
  const byPort = new Map();
  for (const c of rt.conns) if (isLoop(c.ra) || TUN_ADDRS.has(c.la)) byPort.set(c.lp, c.n);
  const now = Date.now();
  for (const l of lines) {
    const m = ACCESS_RE.exec(l);
    if (!m) continue;
    m[8] = plainTag(m[8]); const host = m[5].replace(/^\[|\]$/g, '');
    const key = host + ':' + m[6];
    let x = rt.sites.get(key);
    if (!x) { x = { host, port: m[6], count: 0, apps: new Set(), out: m[8], last: now }; rt.sites.set(key, x); }
    x.count++; x.last = now; x.out = m[8];
    const app = byPort.get(Number(m[3]));
    if (app) x.apps.add(app);
  }
  if (rt.sites.size > 3000) {
    const keep = [...rt.sites.entries()].sort((a, b) => b[1].last - a[1].last).slice(0, 2000);
    rt.sites = new Map(keep);
  }
  if (rt.page === 'home') renderActivity();
  if (rt.page === 'network' && rt.netView === 'sites') renderNetwork(true);
}

function renderActivity() {
  const box = $('homeActivity');
  const recent = [...rt.sites.values()].sort((a, b) => b.last - a.last).slice(0, 40);
  if (!rt.connected || !recent.length) {
    const apps = new Map();
    for (const c of rt.conns) if (c.route !== 'listen' && c.route !== 'local' && c.path) apps.set(c.path, (apps.get(c.path) || 0) + 1);
    const top = [...apps.entries()].sort((a, b) => b[1] - a[1]).slice(0, 25);
    if (!top.length) { box.innerHTML = '<div class="row plain"><span class="row-sub">Connect to see which sites and apps are using the network.</span></div>'; return; }
    box.innerHTML = top.map(([path, n]) => {
      const name = path.split('\\').pop();
      return `<button class="row act-row" data-go-net>${appIcon(path, name)}<span class="row-main"><span class="row-title">${esc(name)}</span></span><span class="row-value">${n} connection${n > 1 ? 's' : ''}</span></button>`;
    }).join('');
  } else {
    box.innerHTML = recent.map((x) => {
      const [lbl, cls] = x.out === 'block' ? ['Blocked', 'fw'] : x.out === 'direct' ? ['Direct', 'direct'] : ['VPN', 'vpn'];
      return `<button class="row act-row" data-go-net><span class="type-ico domain">${TYPE_ICON.domain}</span><span class="row-main"><span class="row-title">${esc(x.host)}</span><span class="row-sub">${esc([...x.apps].join(', ') || 'port ' + x.port)}</span></span><span class="pill ${cls}">${lbl}</span></button>`;
    }).join('');
  }
  $$('[data-go-net]', box).forEach((b) => b.addEventListener('click', () => { rt.netView = rt.connected && rt.sites.size ? 'sites' : 'apps'; go('network'); }));
}

// =====================================================================
// Firewall
// =====================================================================
function renderFirewall() {
  const fw = state.firewall;
  $('fwAdmin').classList.toggle('hidden', !!rt.info.admin);
  $('ksLan').checked = fw.ksLan; $('ksDns').checked = fw.ksDns;
  $$('.killswitch').forEach((x) => { x.checked = !!fw.killSwitch; });
  loadIcons([...fw.apps.map((a) => a.path), ...fw.ksApps]);
  const toggle = (kind, id, on) => `<span class="switch"><input type="checkbox" ${on !== false ? 'checked' : ''} data-fwt="${kind}:${id}"><i></i></span>`;
  const del = (kind, id) => `<button class="mini del" data-fwd="${kind}:${id}" title="Remove"><svg viewBox="0 0 24 24"><path d="M18 6 6 18M6 6l12 12"/></svg></button>`;
  $('fwIps').innerHTML = fw.ips.map((x) => `<div class="row"><span class="type-ico ip">${TYPE_ICON.ip}</span><span class="row-main"><span class="row-title mono-t">${esc(x.value)}</span>${x.note ? `<span class="row-sub">${esc(x.note)}</span>` : ''}</span>${ccBadge(x.value.includes('/') || x.value.includes('-') ? '' : (rt.geo?.[x.value] || ''))}${toggle('ips', x.id, x.enabled)}${del('ips', x.id)}</div>`).join('')
    || '<div class="empty-row">No blocked IPs. Right-click a connection in Network to block it.</div>';
  $('fwApps').innerHTML = fw.apps.map((x) => `<div class="row">${appIcon(x.path, x.name)}<span class="row-main"><span class="row-title">${esc(x.name)}</span><span class="row-sub">${esc(x.path)}</span></span>${toggle('apps', x.id, x.enabled)}${del('apps', x.id)}</div>`).join('')
    || '<div class="empty-row">No blocked apps.</div>';
  $('fwPorts').innerHTML = fw.ports.map((x) => `<div class="row"><span class="type-ico app">${TYPE_ICON.app}</span><span class="row-main"><span class="row-title">${esc(x.proto === 'ANY' ? 'TCP + UDP' : x.proto)} ${esc(x.port)}</span>${x.note ? `<span class="row-sub">${esc(x.note)}</span>` : ''}</span>${toggle('ports', x.id, x.enabled)}${del('ports', x.id)}</div>`).join('')
    || '<div class="empty-row">No closed ports.</div>';
  $('ksApps').innerHTML = fw.ksApps.map((p) => `<div class="row">${appIcon(p, p.split('\\').pop())}<span class="row-main"><span class="row-title">${esc(p.split('\\').pop())}</span><span class="row-sub">${esc(p)}</span></span>${del('ksApps', p)}</div>`).join('')
    || '<div class="empty-row">Only V2Link and Xray are allowed.</div>';
  $$('[data-fwt]').forEach((cb) => cb.addEventListener('change', () => {
    const [kind, id] = cb.dataset.fwt.split(':');
    const it = fw[kind].find((x) => x.id === id);
    if (it) { it.enabled = cb.checked; fwChanged(); }
  }));
  $$('[data-fwd]').forEach((b) => b.addEventListener('click', () => {
    const [kind, ...rest] = b.dataset.fwd.split(':');
    fwRemove(kind, rest.join(':'));
  }));
  const geoNeed = fw.ips.map((x) => x.value).filter((v) => V2Common.isIp(v) && !(rt.geo && v in rt.geo));
  if (geoNeed.length) api('geo', { ips: geoNeed }).then((r) => { rt.geo = { ...(rt.geo || {}), ...r }; renderFirewall(); }).catch(() => {});
  renderSide();
}

async function needAdmin(what) {
  if (rt.info.admin) return true;
  if (await confirmBox('Administrator rights needed', `${what} needs administrator rights. Restart V2Link as administrator now?`, { ok: 'Restart' })) elevate(rt.connected);
  return false;
}

async function syncFirewall(silent) {
  const fw = state.firewall;
  if (!rt.info.admin) return false;
  try {
    const n = await api('fwSync', {
      ips: fw.ips.filter((x) => x.enabled !== false).map((x) => x.value),
      apps: fw.apps.filter((x) => x.enabled !== false).map((x) => x.path),
      ports: fw.ports.filter((x) => x.enabled !== false).map((x) => ({ port: Number(x.port), proto: x.proto })),
    });
    $('fwInfo').textContent = `${n} rule${n === 1 ? '' : 's'} active`;
    if (!silent) toast('Firewall updated', 'ok');
    return true;
  } catch (e) { toast('Firewall: ' + e.message, 'err'); return false; }
}
function fwChanged() { save(); renderFirewall(); syncFirewall(true); reconnectSoon(); if (rt.page === 'network') { for (const c of rt.conns) c.route = classify(c); renderNetwork(); } }
function fwRemove(kind, id) {
  const fw = state.firewall;
  if (kind === 'ksApps') { fw.ksApps = fw.ksApps.filter((p) => p !== id); save(); renderFirewall(); if (fw.killSwitch) applyKillSwitch(true, true); return; }
  fw[kind] = fw[kind].filter((x) => x.id !== id);
  fwChanged();
  toast('Removed');
}
async function fwAddIp(value, note) {
  if (!(await needAdmin('Blocking an IP for every app'))) {
    // still block it inside V2Link
    upsertRule(normalizeRule({ type: 'ip', value, action: 'block' }));
    return;
  }
  if (state.firewall.ips.some((x) => x.value === value)) return toast('Already blocked');
  state.firewall.ips.push({ id: uid(), value, note: note || '', enabled: true });
  fwChanged();
  toast(value + ' blocked', 'ok');
}
async function fwAddApp(path) {
  if (!path || !(await needAdmin('Blocking an app'))) return;
  if (state.firewall.apps.some((x) => x.path.toLowerCase() === path.toLowerCase())) return toast('Already blocked');
  const name = path.split('\\').pop();
  if (/\\(v2link|xray)\.exe$/i.test(path)) return toast("V2Link can't block itself", 'err');
  state.firewall.apps.push({ id: uid(), path, name, enabled: true });
  fwChanged();
  toast(name + ' blocked', 'ok');
}
async function fwAddPort(port, proto, note) {
  if (!(await needAdmin('Closing a port'))) return;
  if (state.firewall.ports.some((x) => Number(x.port) === Number(port) && x.proto === proto)) return toast('Already closed');
  state.firewall.ports.push({ id: uid(), port: Number(port), proto, note: note || '', enabled: true });
  fwChanged();
  toast(`Port ${port} closed`, 'ok');
}
function ksAddApp(path) {
  if (!path) return;
  if (!state.firewall.ksApps.some((p) => p.toLowerCase() === path.toLowerCase())) state.firewall.ksApps.push(path);
  save(); renderFirewall();
  if (state.firewall.killSwitch) applyKillSwitch(true, true);
  toast(path.split('\\').pop() + ' allowed', 'ok');
}

async function applyKillSwitch(on, silent) {
  const fw = state.firewall;
  if (!(await needAdmin('The kill switch'))) { $$('.killswitch').forEach((x) => { x.checked = !!fw.killSwitch; }); return; }
  if (on && !silent && !rt.connected) {
    if (!(await confirmBox('Turn on the kill switch?', 'You are not connected, so the internet will be blocked until you connect or turn the kill switch off.', { ok: 'Turn On', danger: true }))) {
      $$('.killswitch').forEach((x) => { x.checked = false; }); return;
    }
  }
  try {
    fw.killSwitch = await api('killSwitch', { on, apps: fw.ksApps, lan: fw.ksLan, dns: fw.ksDns, tun: [V2Config.TUN_V4, V2Config.TUN_V6] });
    save();
    if (!silent) toast(on ? 'Kill switch on' : 'Kill switch off', on ? 'ok' : '');
  } catch (e) { toast(e.message, 'err'); }
  renderHome(); renderFirewall(); renderSide();
}

$('ksLan').addEventListener('change', (e) => { state.firewall.ksLan = e.target.checked; save(); if (state.firewall.killSwitch) applyKillSwitch(true, true); });
$('ksDns').addEventListener('change', (e) => { state.firewall.ksDns = e.target.checked; save(); if (state.firewall.killSwitch) applyKillSwitch(true, true); });
$('ksAddApp').onclick = () => pickApp('Allow App', (a) => ksAddApp(a.path));
$('fwAddApp').onclick = async () => { if (await needAdmin('Blocking an app')) pickApp('Block App', (a) => fwAddApp(a.path)); };
$('fwAddIp').onclick = () => inputSheet('Block IP Address', [{ id: 'v', label: 'IP / Range', placeholder: '1.2.3.4 or 1.2.3.0/24' }, { id: 'n', label: 'Note', placeholder: 'optional' }],
  'Blocked in both directions for every app on this PC.', (v) => {
    const val = v.v.trim();
    if (!(isCidr(val) || isRange(val))) { toast('Enter an IP, CIDR or range', 'err'); return false; }
    fwAddIp(val, v.n.trim());
    return true;
  });
$('fwAddPort').onclick = () => inputSheet('Close Port', [{ id: 'p', label: 'Port', placeholder: '3389', type: 'number' }, { id: 'proto', label: 'Protocol', options: ['TCP', 'UDP', 'ANY'] }, { id: 'n', label: 'Note', placeholder: 'optional' }],
  'Blocks incoming connections from other devices to this port.', (v) => {
    const port = Number(v.p);
    if (!(port > 0 && port < 65536)) { toast('Enter a port between 1 and 65535', 'err'); return false; }
    fwAddPort(port, v.proto, v.n.trim());
    return true;
  });
$('fwApply').onclick = async () => { if (await needAdmin('Applying firewall rules')) { await syncFirewall(); if (state.firewall.killSwitch) applyKillSwitch(true, true); } };
$('fwReset').onclick = async () => {
  if (!(await needAdmin('Removing firewall rules'))) return;
  if (!(await confirmBox('Remove all V2Link firewall rules?', 'Blocked IPs, apps and closed ports will be unblocked and the kill switch turned off. Your lists in V2Link are kept but disabled.', { ok: 'Remove', danger: true }))) return;
  try {
    await api('fwReset');
    const fw = state.firewall;
    fw.killSwitch = false;
    for (const k of ['ips', 'apps', 'ports']) fw[k].forEach((x) => { x.enabled = false; });
    save(); renderFirewall(); renderHome(); reconnectSoon();
    toast('Firewall rules removed', 'ok');
  } catch (e) { toast(e.message, 'err'); }
};
$('fwVerify').onclick = async () => {
  const c = $('fwConsole');
  c.classList.remove('hidden');
  if (!rt.info.admin) { c.textContent = 'Run V2Link as administrator to read Windows Firewall rules.'; return; }
  const list = await api('fwList');
  c.textContent = list.length ? list.map((r) => `${r.enabled ? '●' : '○'} ${r.action.toUpperCase().padEnd(6)} ${r.dir.padEnd(4)} ${r.name}`).join('\n') : 'V2Link has no rules in Windows Firewall right now.';
};

function inputSheet(title, fields, hint, onOk) {
  $('inTitle').textContent = title;
  $('inHint').textContent = hint || '';
  $('inFields').innerHTML = fields.map((f) => f.options
    ? `<div class="frow"><label>${esc(f.label)}</label><select id="in_${f.id}">${f.options.map((o) => `<option>${esc(o)}</option>`).join('')}</select></div>`
    : `<div class="frow"><label>${esc(f.label)}</label><input type="${f.type || 'text'}" id="in_${f.id}" placeholder="${esc(f.placeholder || '')}" spellcheck="false"></div>`).join('');
  $('inSave').onclick = () => {
    const v = {};
    fields.forEach((f) => { v[f.id] = $('in_' + f.id).value; });
    if (onOk(v) !== false) closeSheets();
  };
  $$('#inFields input').forEach((i) => i.addEventListener('keydown', (e) => { if (e.key === 'Enter') $('inSave').click(); }));
  openSheet('inputSheet');
  setTimeout(() => $('in_' + fields[0].id).focus(), 80);
}

// =====================================================================
// Logs
// =====================================================================
async function refreshLog() {
  if (rt.page !== 'logs') return;
  seg($('logSeg'), rt.logView);
  const v = $('logView');
  const atBottom = v.scrollTop + v.clientHeight >= v.scrollHeight - 30;
  let text = '';
  try {
    if (rt.logView === 'xray') text = await api('xrayLog', { lines: 400 });
    else if (rt.logView === 'app') text = await api('appLog', { lines: 400 });
    else if (rt.logView === 'lan') text = await api('lanLog', { lines: 400 });
    else {
      const p = activeProfile();
      try { text = p ? JSON.stringify(JSON.parse(startArgs(p).config), null, 2).replace(/"(id|password|publicKey|secretKey|auth)": "[^"]+"/g, '"$1": "••••••"') : 'No server selected.'; }
      catch (e) { text = e.message; }
    }
  } catch (e) { text = e.message; }
  if (v.textContent !== text) {
    v.textContent = text || '(empty)';
    if (atBottom || rt.logView === 'config') v.scrollTop = rt.logView === 'config' ? 0 : v.scrollHeight;
  }
}
onSeg($('logSeg'), (v) => { rt.logView = v; refreshLog(); });
$('logCopy').onclick = () => copy($('logView').textContent);
$('logFolder').onclick = () => api('openFolder', { which: 'logs' });
$('logClear').onclick = async () => { await api('clearLogs'); refreshLog(); toast('Logs cleared'); };

// =====================================================================
// Settings
// =====================================================================
const BOUND = ['failover', 'autoConnect', 'closeToTray', 'minimizeToTray', 'keepWarm', 'allowPlainVless', 'socksPort', 'httpPort', 'allowLan', 'blockQuic', 'tunMtu', 'tunIpv6', 'tunLeak', 'tunQuic', 'autoBy', 'autoEvery', 'udpServer',
  'fragment', 'fragPackets', 'fragLength', 'fragInterval', 'mux', 'muxConcurrency', 'accessLog', 'logLevel', 'autoUpdate', 'hotkey', 'autoCheckUpdate'];
const UDP_SUBS = {
  '': 'Same server as everything else',
  direct: 'Without the VPN: lowest ping, if your network allows the game or call',
  auto: 'The server that tests best for voice; checked again every few minutes',
};
function renderSettings() {
  const s = S();
  // Voice & Games: same server, direct, best for voice, or one server
  const us = $('udpServer');
  if (us) {
    const list = state.profiles.filter((p) => !isNotice(p));
    if (s.udpServer && !['direct', 'auto'].includes(s.udpServer) && !list.some((p) => p.id === s.udpServer)) s.udpServer = '';
    us.innerHTML = [['', 'Same as the main server'], ['direct', 'Direct, without the VPN'], ['auto', 'Best for voice (auto)'], ...list.map((p) => [p.id, p.name])]
      .map(([v, n]) => `<option value="${esc(v)}">${esc(n)}</option>`).join('');
    $('udpServerSub').textContent = UDP_SUBS[s.udpServer] ?? 'Calls and games use this server; everything else uses the main one';
  }
  $('autoBySub').textContent = { ping: 'Xray checks every server’s ping itself', down: 'Tests download speed through each server', up: 'Tests upload speed through each server', voice: 'Tests UDP ping, jitter and loss — best for Discord and games' }[s.autoBy || 'ping'];
  for (const k of BOUND) {
    const el = $(k);
    if (!el) continue;
    if (el.type === 'checkbox') el.checked = !!s[k]; else el.value = s[k] ?? '';
  }
  $$('[data-dep]').forEach((el) => el.classList.toggle('hidden', !s[el.dataset.dep]));
  seg($('themeSeg'), s.theme || 'system');
  seg($('modeSeg2'), s.mode);
  const i = rt.info;
  $('adminSub').textContent = i.admin ? 'V2Link has them, so everything here works' : 'Needed for Whole PC mode, the firewall, the kill switch and LAN Party games';
  $('elevateBtn2').classList.toggle('hidden', !!i.admin);
  $('autostart').checked = !!i.autostart;
  $('desktopShortcut').checked = !!i.desktopShortcut;
  $('autostartSub').textContent = i.autostart === 'admin' ? 'Starts minimized, as administrator' : 'Starts minimized in the tray';
  $('coreSub').textContent = i.xray ? `Version ${i.xray}` : 'Not installed';
  $('dlXray').textContent = i.xray ? 'Update' : 'Download';
  $('geoSub').textContent = i.geoip && i.geosite ? `Updated ${i.geoDate}` : 'Missing';
  $('wintunSub').textContent = i.wintun ? 'Installed. Whole PC mode and LAN Party need it' : 'Not installed. Whole PC mode and LAN Party need it';
  $('dlWintun').textContent = i.wintun ? 'Re-download' : 'Download';
  $('aboutVer').textContent = `Version ${i.version || ''} · Xray ${i.xray || '—'}`;
  $('lanSub').textContent = s.allowLan ? `Others can use ${lanHint()}:${s.socksPort} (SOCKS) or :${s.httpPort} (HTTP)` : "Phones and other PCs can use this PC's proxy";
  const last = Math.max(0, ...state.subs.map((x) => x.updatedAt || 0));
  $('subsInfo').textContent = state.subs.length ? `${state.subs.length} · ${last ? new Date(last).toLocaleString() : 'never'}` : 'None';
}
function lanHint() {
  const c = rt.conns.find((x) => x.la && /^(192\.168|10\.|172\.(1[6-9]|2\d|3[01]))/.test(x.la));
  return c ? c.la : 'this PC';
}
for (const k of BOUND) {
  const el = $(k);
  if (!el) continue;
  el.addEventListener('change', () => {
    let v = el.type === 'checkbox' ? el.checked : el.value.trim();
    if (el.type === 'number') {
      v = parseInt(v, 10);
      const min = Number(el.min) || 1, max = Number(el.max) || 65535;
      if (!(v >= min && v <= max)) { toast('Invalid value', 'err'); el.value = S()[k]; return; }
      if ((k === 'socksPort' && v === S().httpPort) || (k === 'httpPort' && v === S().socksPort)) { toast('Ports must be different', 'err'); el.value = S()[k]; return; }
    }
    saveSettings({ [k]: v });
    renderSettings();
  });
}
onSeg($('themeSeg'), (v) => { saveSettings({ theme: v }); applyTheme(v); });
$('autostart').addEventListener('change', async (e) => {
  try { await api('autostart', { on: e.target.checked, admin: e.target.checked && rt.info.admin }); }
  catch (err) { toast(err.message, 'err'); }
  rt.info = await api('info'); renderSettings();
});
$('desktopShortcut').addEventListener('change', async (e) => {
  try { rt.info.desktopShortcut = await api('shortcut', { on: e.target.checked }); toast(rt.info.desktopShortcut ? 'Shortcut added to the desktop' : 'Desktop shortcut removed'); }
  catch (err) { toast(err.message, 'err'); }
  renderSettings();
});
$$('.elevateBtn').forEach((b) => b.addEventListener('click', () => elevate(rt.connected)));
$('openCore').onclick = () => api('openFolder', { which: 'core' });
$('openData').onclick = () => api('openFolder', { which: 'data' });
$('dlXray').onclick = () => downloadCore('xray');
$('dlGeo').onclick = () => downloadCore('geo');
$('dlWintun').onclick = () => downloadCore('wintun');

function elevate(resume) {
  state.resumeAfterRestart = !!resume;
  api('save', { data: JSON.stringify(state) }).finally(() => api('elevate'));
}

let downloading = false;
async function downloadCore(what) {
  if (downloading) return;
  if (what === 'xray' && rt.connected) {
    if (!(await confirmBox('Disconnect to update?', 'Xray must be stopped to replace it. V2Link will download through the VPN first, then reconnect.', { ok: 'Update' }))) return;
  }
  downloading = true;
  const pr = $('dlProgress');
  pr.classList.remove('hidden');
  pr.querySelector('span').textContent = 'Starting…';
  go('settings');
  const wasConnected = rt.connected;
  try {
    if (what === 'xray' && rt.connected) {
      // fetch through the tunnel, then swap the binary while disconnected
      await disconnect(true);
    }
    rt.info = await api('download', { what });
    toast('Download complete', 'ok');
    if (wasConnected && what === 'xray') connect();
    else if (rt.connected && what === 'geo') reconnectSoon();
  } catch (e) {
    toast('Download failed: ' + e.message, 'err');
    if (wasConnected && !rt.connected) connect();
  }
  pr.classList.add('hidden');
  downloading = false;
  renderSettings(); renderBanners();
}

// ---------- backup ----------
$('exportBtn').onclick = async () => {
  const data = { v2link_backup: 1, app: 'desktop', exportedAt: new Date().toISOString(), profiles: state.profiles, subs: state.subs, settings: state.settings, activeId: state.activeId, firewall: state.firewall, lan: state.lan };
  const f = await api('saveFile', { name: `v2link-backup-${new Date().toISOString().slice(0, 10)}.json`, data: JSON.stringify(data, null, 2), filter: 'Backup|*.json' });
  if (f) toast('Backup saved', 'ok');
};
$('importBackupBtn').onclick = async () => {
  const f = await api('pickFile', { filter: 'Backup|*.json|All files|*.*' });
  if (f && !(await maybeRestore(f.text))) toast('This file is not a V2Link backup', 'err');
};
async function maybeRestore(text) {
  let j;
  try { j = JSON.parse(text); } catch (e) { return false; }
  if (!j || j.v2link_backup !== 1) return false;
  if (!(await confirmBox('Restore backup?', `${j.profiles?.length || 0} servers, rules and settings will replace your current data.`, { ok: 'Restore' }))) return true;
  if (rt.connected) await disconnect();
  state.profiles = j.profiles || []; state.subs = j.subs || [];
  state.settings = normalizeSettings({ ...j.settings, theme: j.settings?.theme || S().theme });
  if (j.firewall) state.firewall = normalizeFirewall(j.firewall);
  if (j.lan) { state.lan = normalizeLan(j.lan); lanApply(); }
  state.activeId = j.activeId || state.profiles[0]?.id || null;
  save(); closeSheets(); render(); renderSettings(); updateTray();
  if (j.firewall) syncFirewall(true);
  toast('Backup restored', 'ok');
  return true;
}
$('clearBtn').onclick = async () => {
  if (!state.profiles.length || !(await confirmBox('Delete all servers?', 'All servers and subscriptions will be deleted. This cannot be undone.', { ok: 'Delete All', danger: true }))) return;
  if (rt.connected) await disconnect();
  state.profiles = []; state.subs = []; state.activeId = null; state.latency = {};
  save(); render(); updateTray();
  toast('All servers deleted');
};

// =====================================================================
// Tray + host events
// =====================================================================
function updateTray() {
  const p = activeProfile();
  api('tray', {
    connected: rt.connected, mode: S().mode, busy: rt.busy, server: p ? V2I18n.t(p.name) : '', closeToTray: S().closeToTray, minimizeToTray: S().minimizeToTray !== false,
    rtl: V2I18n.rtl, labels: Object.fromEntries(['Connected', 'Not Connected', 'Disconnect', 'Connect', 'Mode', 'System Proxy', 'TUN · Whole System', 'Ports Only', 'Server', 'Network', 'Tools', 'Firewall', 'Settings', 'Open V2Link', 'Quit'].map((k) => [k, V2I18n.t(k)])),
    servers: [...(state.profiles.length > 1 ? [{ id: 'auto', name: 'Auto · Best Server', active: state.activeId === 'auto' }] : []),
      ...state.profiles.slice(0, 40).map((x) => ({ id: x.id, name: x.name, active: x.id === state.activeId }))],
  }).catch(() => {});
}

// other scripts add their events here, and what they need once the app is loaded
const hostEvents = {}, ready = [() => { setTimeout(findHome, 5000); setInterval(findHome, 600000); }];
function onHostEvent(evt, data) {
  if (hostEvents[evt]) { hostEvents[evt](data); return; }
  if (evt === 'tray') {
    if (data.action === 'toggle') { rt.connected ? disconnect() : connect(); if (data.hotkey) api('notify', { title: 'V2Link', text: rt.connected ? 'Disconnecting…' : 'Connecting…' }).catch(() => {}); }
    else if (data.action === 'mode') setMode(data.value);
    else if (data.action === 'server') selectServer(data.value);
    else if (data.action === 'page') go(data.value);
  } else if (evt === 'core-exit') {
    rt.connected = false; rt.since = null;
    render(); updateTray();
    showAlert('Xray stopped unexpectedly:\n' + (data && data.error || ''));
    api('notify', { title: 'V2Link disconnected', text: 'Xray stopped unexpectedly. Open V2Link for details.', error: true });
  } else if (evt === 'speed') onSpeed(data);
  else if (evt === 'lan-exit') onLanExit(data);
  else if (evt === 'open-link') openLink(data);
  else if (evt === 'update-progress') onUpdateProgress(data);
  else if (evt === 'resume') {
    if (rt.connected) setTimeout(reconnectSoon, 2500);
  } else if (evt === 'download') {
    const pr = $('dlProgress');
    pr.querySelector('i').style.width = data.p >= 0 ? Math.round(data.p * 100) + '%' : '30%';
    pr.querySelector('span').textContent = `${data.label} ${data.p >= 0 ? Math.round(data.p * 100) + '%' : ''}`;
  }
}

// =====================================================================
// Init
// =====================================================================
async function init() {
  if (!hasHost) { document.body.innerHTML = '<p style="padding:40px">Open V2Link.exe to use this app.</p>'; return; }
  rt.info = await api('info');
  await load();
  applyTheme(S().theme);
  renderQuickAdd();
  // sync state with reality
  try {
    const st = await api('status');
    if (st.running) {
      rt.connected = true; rt.since = st.since; rt.mode = st.mode; rt.pid = st.pid;
      if (activeProfile()) resolveServerIps(activeProfile());
      setTimeout(testConnection, 300);
    }
  } catch (e) { /* ignore */ }
  if (state.firewall.killSwitch !== rt.info.killSwitch) { state.firewall.killSwitch = !!rt.info.killSwitch; save(); }
  render(); renderSettings(); updateTray();
  await afterInit();
  for (const f of ready) { try { f(); } catch (e) { console.error(e); } }
  refreshConns(true);
  if (rt.info.admin && (state.firewall.ips.length || state.firewall.apps.length || state.firewall.ports.length)) syncFirewall(true);

  const resume = state.resumeAfterRestart;
  if (resume) { state.resumeAfterRestart = false; save(); }
  if (!rt.connected && activeProfile() && (resume || S().autoConnect)) connect();

  // subscriptions
  const every = () => Math.max(1, Math.min(24, ...state.subs.map((x) => x.interval || 12))) * 3600e3;
  const due = () => S().autoUpdate && state.subs.length && Date.now() - (state.subsCheckedAt || 0) > every();
  setTimeout(() => { if (due()) updateSubs(); }, 8000);
  setInterval(() => { if (due()) updateSubs(); }, 30 * 60e3);

  // live loops
  setInterval(() => { pollStats(); if (rt.connected) { $('sTime').textContent = duration(Date.now() - rt.since); } renderSide(); }, 1000);
  let homeN = 0; setInterval(() => { if (document.hidden) return; if (rt.page === 'network' || $('pickSheet').classList.contains('open') || (rt.page === 'home' && ++homeN % 3 === 0)) refreshConns(); }, Math.max(1, S().monitorEvery) * 1000);
  setInterval(pollAccess, 2000);
  setInterval(() => { if ($('logFollow').checked && rt.page === 'logs' && rt.logView !== 'config') refreshLog(); }, 2000);
}
rt.page = 'home';
