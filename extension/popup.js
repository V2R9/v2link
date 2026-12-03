'use strict';
const $ = (id) => document.getElementById(id);
const { DEFAULT_SETTINGS, normalizeSettings, cleanDomain, isValidDomain, siteHost, ruleFor, routeFor, countryTlds } = V2Common;
const isTab = location.search.includes('tab=1');
if (isTab) document.body.classList.add('tab');

let state = { profiles: [], subs: [], activeId: null, settings: normalizeSettings({}), connected: false, connectedAt: null, latency: {} };
let busy = false;
let lastTest = null;
let currentHost = '';
let helperOk = null;
let sortMode = 'manual';
try { sortMode = localStorage.getItem('v2link-sort') || 'manual'; } catch (e) { /* ignore */ }

const send = (msg) => chrome.runtime.sendMessage(msg);
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const icon = (d, cls = '') => `<svg class="${cls}" viewBox="0 0 24 24">${d}</svg>`;
const uid = () => (crypto.randomUUID ? crypto.randomUUID() : 'id' + Math.random().toString(36).slice(2));
const I = {
  check: '<path d="m5 12 5 5 9-10"/>',
  bolt: '<path d="M13 2 4 14h7l-1 8 9-12h-7l1-8Z"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  chev: '<path d="m9 6 6 6-6 6"/>',
  servers: '<rect x="3" y="4" width="18" height="7" rx="2"/><rect x="3" y="13" width="18" height="7" rx="2"/>',
  rules: '<path d="M3 6h11M3 12h7M3 18h11"/><path d="m16 15 3 3 3-3M19 6v12"/>',
};
const GLOBE = 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#8e8e93" stroke-width="1.8" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/></svg>');
const QUICK = ['youtube.com', 'instagram.com', 'x.com', 'telegram.org', 'web.whatsapp.com', 'chatgpt.com', 'claude.ai', 'github.com', 'discord.com', 'reddit.com', 'spotify.com', 'facebook.com', 'linkedin.com', 'medium.com'];
const KIND_LABEL = { ss: 'SS', outline: 'Outline', vless: 'VLESS', vmess: 'VMess', trojan: 'Trojan', hysteria2: 'Hysteria2', wireguard: 'WireGuard', auto: 'Auto' };
const KIND_COLOR = { ss: 'orange', outline: 'green', vless: 'teal', vmess: 'indigo', trojan: 'pink', hysteria2: 'purple', wireguard: 'red', auto: 'green' };
const ask = (text) => confirm(V2I18n.t(text));
const isJsonOnly = (ob) => !!ob && (ob.protocol === 'hysteria' || ob.protocol === 'wireguard');
const isUdp = (p) => isJsonOnly(p.outbound) || (p.outbound && p.outbound.streamSettings && p.outbound.streamSettings.network === 'kcp');
function bytes(n) {
  n = Number(n) || 0;
  const u = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0; while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n >= 100 || i === 0 ? Math.round(n) : n.toFixed(1)} ${u[i]}`;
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
  return parts.map((x) => V2I18n.t(x)).join(' · ');
}
// servers used by "Auto · Best Server"
function poolOf() {
  const from = state.settings.autoPool || 'all';
  return state.profiles.filter((p) => from === 'all' || (from === 'mine' ? !p.subId : p.subId === from));
}
const ACTION_LABEL = { proxy: 'VPN', direct: 'Direct', block: 'Blocked' };
const ROUTE_NOTE = {
  all: () => 'Every site goes through the VPN unless a rule below says otherwise.',
  'bypass-country': () => `Sites in ${countryName(state.settings.country)} (${tldText(state.settings.country)}) go direct, everything else through the VPN. Rules below override this.`,
  selected: () => 'Only sites with a VPN rule below use the VPN. Everything else goes direct.',
};
const ROUTE_SUB = {
  all: () => 'Chrome traffic is protected',
  'bypass-country': () => `${countryName(state.settings.country)} sites go direct`,
  selected: () => 'Only your VPN rules use the proxy',
};
const countryName = (c) => { try { return new Intl.DisplayNames([V2I18n.lang, 'en'], { type: 'region' }).of(String(c).toUpperCase()); } catch (e) { return String(c).toUpperCase(); } };
const tldText = (c) => countryTlds(c).map((t) => '.' + t).join(' ');
// All ISO 3166 countries, named in English
const COUNTRIES = (() => {
  const out = [];
  let dn = null;
  try { dn = new Intl.DisplayNames([V2I18n.lang, 'en'], { type: 'region' }); } catch (e) { /* ignore */ }
  const skip = new Set(['EU', 'EZ', 'UN', 'ZZ', 'QO', 'XA', 'XB', 'AA', 'XK']);
  for (let a = 65; a <= 90; a++) for (let b = 65; b <= 90; b++) {
    const code = String.fromCharCode(a, b);
    if (skip.has(code) || /^(Q[M-Z]|X[A-Z])$/.test(code)) continue;
    let name = code;
    try { name = dn ? dn.of(code) : code; } catch (e) { continue; }
    if (!name || name === code || /unknown|pseudo/i.test(name)) continue;
    out.push([code.toLowerCase(), name]);
  }
  return out.sort((x, y) => x[1].localeCompare(y[1]));
})();
function guessCountry() {
  const langs = [...(navigator.languages || []), navigator.language || ''];
  for (const l of langs) { const m = /[-_]([A-Za-z]{2})$/.exec(l); if (m) return m[1].toLowerCase(); }
  return '';
}
const regionName = (() => {
  try { const d = new Intl.DisplayNames([V2I18n.lang, 'en'], { type: 'region' }); return (c) => { try { return d.of(c); } catch (e) { return c; } }; }
  catch (e) { return (c) => c; }
})();

// ---------------- helpers ----------------
let toastTimer;
function toast(text, type = '') {
  const t = $('toast');
  t.textContent = text;
  t.className = 'toast show ' + type;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.className = 'toast ' + type; }, 2200);
}
function showAlert(text) { $('alert').textContent = text || ''; $('alert').classList.toggle('hidden', !text); }
function kindOf(p) { return p.kind || (p.protocol === 'shadowsocks' ? 'ss' : p.protocol === 'hysteria' ? 'hysteria2' : p.protocol); }
function latClass(ms) { return ms < 0 ? 'bad' : ms < 300 ? 'good' : ms < 800 ? 'mid' : 'bad'; }
function latText(ms) { return ms == null ? '' : ms < 0 ? 'timeout' : `${ms} ms`; }
function favicon(domain) {
  try { return chrome.runtime.getURL(`/_favicon/?pageUrl=${encodeURIComponent('https://' + domain)}&size=32`); } catch (e) { return GLOBE; }
}
function setFav(img, domain) { img.onerror = () => { img.onerror = null; img.src = GLOBE; }; img.src = domain ? favicon(domain) : GLOBE; }
function serverName(id) { return state.profiles.find((p) => p.id === id)?.name; }

function setTheme(t) {
  if (t === 'light' || t === 'dark') document.documentElement.setAttribute('data-theme', t);
  else document.documentElement.removeAttribute('data-theme');
  try { localStorage.setItem('v2link-theme', t); } catch (e) { /* ignore */ }
}

function go(page) {
  document.querySelectorAll('.page').forEach((p) => p.classList.toggle('active', p.dataset.page === page));
  document.querySelectorAll('.tabbar button').forEach((b) => b.classList.toggle('active', b.dataset.go === page));
  if (page === 'settings') checkHelper();
}

function openSheet(id) {
  document.querySelectorAll('.sheet').forEach((s) => s.classList.toggle('open', s.id === id));
  $('sheetBackdrop').classList.add('open');
}
function closeSheets() {
  document.querySelectorAll('.sheet').forEach((s) => s.classList.remove('open'));
  $('sheetBackdrop').classList.remove('open');
}
const sheetOpen = (id) => $(id).classList.contains('open');

async function saveSettings(patch) {
  state.settings = { ...state.settings, ...patch };
  await chrome.storage.local.set({ settings: state.settings });
}

// ---------------- state ----------------
async function load() {
  const s = await chrome.storage.local.get(['profiles', 'subs', 'activeId', 'settings', 'connected', 'connectedAt', 'latency']);
  state = {
    profiles: s.profiles || [],
    subs: s.subs || [],
    activeId: s.activeId || null,
    settings: normalizeSettings(s.settings),
    connected: !!s.connected,
    connectedAt: s.connectedAt || null,
    latency: s.latency || {},
  };
  setTheme(state.settings.theme);
  render();
}

function render() {
  renderHome();
  renderServers();
  renderRules();
  renderSettings();
}

// ---------------- home ----------------
function renderHome() {
  const { connected, settings } = state;
  const active = state.activeId === 'auto'
    ? { id: 'auto', kind: 'auto', name: 'Auto · Best Server', auto: true }
    : state.profiles.find((p) => p.id === state.activeId);

  if (!busy) {
    $('power').className = 'power' + (connected ? ' on' : '');
    $('stateLabel').textContent = connected ? 'Connected' : 'Not Connected';
    $('stateLabel').className = 'state' + (connected ? ' on' : '');
    $('stateSub').textContent = connected
      ? ROUTE_SUB[settings.routing]()
      : (active ? 'Click to connect' : 'Add a server to get started');
  }

  if (active) {
    const k = kindOf(active);
    $('curName').textContent = active.name;
    $('curAddr').textContent = active.auto ? `Fastest of ${poolOf().length} servers` : active.address ? `${active.address}:${active.port}` : '';
    $('curTag').textContent = KIND_LABEL[k] || k;
    $('curTag').className = 'tag ' + k;
    $('curIcon').className = 'row-icon ' + (KIND_COLOR[k] || '');
  } else {
    $('curName').textContent = 'Choose a Server';
    $('curAddr').textContent = 'No server selected';
    $('curTag').className = 'tag hidden';
    $('curIcon').className = 'row-icon gray';
  }

  const t = connected ? lastTest : null;
  $('sIp').textContent = t?.ok ? t.ip : '—';
  $('sLoc').textContent = t?.ok ? regionName(t.loc) : '—';
  $('sPing').textContent = t?.ok ? `${t.ms} ms` : '—';
  $('sPing').className = 'v' + (t?.ok ? ' ' + latClass(t.ms) : '');
  tick();

  for (const id of ['routeSeg', 'routeSeg2']) {
    document.querySelectorAll(`#${id} button`).forEach((b) => b.classList.toggle('active', b.dataset.v === settings.routing));
  }
  $('adblock').checked = !!settings.adblock;
  renderCountry();
  renderSite();
  $('setupBanner').classList.toggle('hidden', !(settings.mode === 'builtin' && helperOk === false));
}

function renderCountry() {
  const s = state.settings;
  const show = s.routing === 'bypass-country';
  document.querySelectorAll('.country-group').forEach((g) => g.classList.toggle('hidden', !show));
  document.querySelectorAll('.country-select').forEach((sel) => {
    if (!sel.options.length) sel.innerHTML = '<option value="">Choose…</option>' + COUNTRIES.map(([c, n]) => `<option value="${c}">${esc(n)}</option>`).join('');
    if (document.activeElement !== sel) sel.value = s.country || '';
  });
  document.querySelectorAll('.country-tld').forEach((el) => { el.textContent = s.country ? `${tldText(s.country)} goes direct` : 'Pick a country'; });
}

function renderSite() {
  const has = !!currentHost;
  $('siteRow').parentElement.classList.toggle('hidden', !has);
  $('noSite').classList.toggle('hidden', has);
  if (!has) return;
  const s = state.settings;
  const own = s.rules.find((r) => r.domain === currentHost);
  const eff = ruleFor(currentHost, s.rules);
  const route = routeFor(currentHost, s);
  $('siteHost').textContent = currentHost;
  setFav($('siteFav'), currentHost);
  let sub = route === 'proxy' ? 'Goes through VPN' : route === 'block' ? 'Blocked' : 'Goes direct';
  if (eff && eff.serverId && route === 'proxy') sub = `Through ${serverName(eff.serverId) || 'a deleted server'}`;
  if (eff && eff.domain !== currentHost) sub += ` · rule for ${eff.domain}`;
  else if (!eff) sub += ' · default';
  $('siteState').textContent = sub;
  const v = own ? own.action : 'auto';
  document.querySelectorAll('#siteSeg button').forEach((b) => b.classList.toggle('active', b.dataset.v === v));
}

function tick() {
  if (!state.connected || !state.connectedAt) { $('sTime').textContent = '—'; return; }
  const sec = Math.max(0, Math.floor((Date.now() - state.connectedAt) / 1000));
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
  $('sTime').textContent = (h ? h + ':' : '') + String(m).padStart(h ? 2 : 1, '0') + ':' + String(s).padStart(2, '0');
}
setInterval(tick, 1000);

// ---------------- servers ----------------
function sortedProfiles(list) {
  if (sortMode === 'name') return list.slice().sort((a, b) => a.name.localeCompare(b.name));
  if (sortMode === 'latency') {
    const v = (p) => { const l = state.latency[p.id]; return l == null ? 1e6 : l < 0 ? 1e7 : l; };
    return list.slice().sort((a, b) => v(a) - v(b));
  }
  return list;
}

function renderServers() {
  document.querySelectorAll('#sortSeg button').forEach((b) => b.classList.toggle('active', b.dataset.v === sortMode));
  const box = $('serverGroups');
  const q = $('search').value.trim().toLowerCase();
  if (!state.profiles.length) {
    box.innerHTML = `<div class="empty">${icon(I.servers)}<b>No Servers</b>Add a v2ray link, an Outline key or a subscription.<br>
      <button class="btn filled" id="emptyAdd">Add Server</button></div>`;
    $('emptyAdd').onclick = openAdd;
    return;
  }
  const groups = [{ id: null, name: 'My Servers' }, ...state.subs];
  let html = '';
  if (state.profiles.length > 1 && !q) {
    const from = state.settings.autoPool || 'all';
    const opts = [['all', 'All Servers'], ...(state.profiles.some((p) => !p.subId) && state.subs.length ? [['mine', 'My Servers']] : []), ...state.subs.map((x) => [x.id, x.name])];
    html += `<div class="group" style="margin-top:6px"><div class="row server auto-row${state.activeId === 'auto' ? ' active' : ''}${state.connected ? ' connected' : ''}" data-id="auto">
      <span class="check">${icon(I.check)}</span>
      <span class="row-main"><span class="row-title">Auto · Best Server</span><span class="row-sub">Uses the fastest server that works, and switches if it fails</span></span>
      <select class="inline-select" id="autoPool" title="Choose from">${opts.map(([v, n]) => `<option value="${esc(v)}"${v === from ? ' selected' : ''}>${esc(n)}</option>`).join('')}</select>
    </div></div>`;
  }
  for (const g of groups) {
    const items = sortedProfiles(state.profiles.filter((p) => (p.subId || null) === g.id)
      .filter((p) => !q || `${p.name} ${p.address} ${p.protocol} ${p.kind || ''}`.toLowerCase().includes(q)));
    if (!items.length) continue;
    const usage = g.id ? subUsageText(g) : '';
    const u = g.usage || {};
    const pct = u.total ? Math.min(100, Math.round(((u.upload || 0) + (u.download || 0)) / u.total * 100)) : 0;
    const soon = u.expire && u.expire * 1000 - Date.now() < 3 * 864e5;
    html += `<div class="group-head"><div class="section-label">${esc(g.name)} · ${items.length}</div>${
      g.id ? `<button class="sub-del" data-sub="${esc(g.id)}">Remove</button>` : ''}</div>`
      + (usage || g.support ? `<div class="sub-usage${pct >= 90 || soon ? ' warn' : ''}"><span class="no-i18n">${esc(usage)}</span>${u.total ? `<i style="--p:${pct}%"></i>` : ''}${g.support ? `<a href="${esc(g.support)}" target="_blank" rel="noopener">Support</a>` : ''}</div>` : '')
      + '<div class="group">';
    for (const p of items) {
      const k = kindOf(p);
      const lat = state.latency[p.id];
      const nRules = state.settings.rules.filter((r) => r.serverId === p.id).length;
      html += `<div class="row server${p.id === state.activeId ? ' active' : ''}${state.connected ? ' connected' : ''}" data-id="${esc(p.id)}">
        <span class="check">${icon(I.check)}</span>
        <span class="row-main"><span class="row-title">${esc(p.name)}</span><span class="row-sub">${esc(p.address ? `${p.address}:${p.port}` : '')}${nRules ? ` · ${nRules} site rule${nRules > 1 ? 's' : ''}` : ''}</span></span>
        <span class="tag ${k}">${esc(KIND_LABEL[k] || k)}</span>
        <span class="lat ${lat != null ? latClass(lat) : ''}">${lat == null && isUdp(p) ? 'UDP' : latText(lat)}</span>
        <span class="server-actions">
          <button class="mini" data-act="ping" title="Test latency">${icon(I.bolt)}</button>
          <button class="mini" data-act="edit" title="Settings">${icon(I.info)}</button>
          <button class="mini del" data-act="del" title="Delete">${icon(I.trash)}</button>
        </span>
      </div>`;
    }
    html += '</div>';
  }
  box.innerHTML = html || '<div class="empty"><b>No Results</b></div>';
}

async function selectServer(id) {
  if (id === state.activeId && state.connected) { go('home'); return; }
  state.activeId = id;
  await chrome.storage.local.set({ activeId: id });
  go('home');
  if (state.connected) connect();
}

async function deleteServer(id) {
  const p = state.profiles.find((x) => x.id === id);
  const used = state.settings.rules.filter((r) => r.serverId === id).length;
  if (used && !ask(`“${p?.name}” is used by ${used} site rule(s). Delete it anyway? Those sites will use the selected server.`)) return false;
  const profiles = state.profiles.filter((x) => x.id !== id);
  const patch = { profiles };
  if (state.activeId === id) patch.activeId = profiles[0]?.id || null;
  if (state.activeId === 'auto' && profiles.length < 2) patch.activeId = profiles[0]?.id || null;
  if (used) patch.settings = { ...state.settings, rules: state.settings.rules.map((r) => (r.serverId === id ? { ...r, serverId: undefined } : r)) };
  await chrome.storage.local.set(patch);
  toast('Server deleted');
  return true;
}

async function removeSub(subId) {
  const sub = state.subs.find((x) => x.id === subId);
  if (!ask(`Remove subscription “${sub?.name}” and its servers?`)) return;
  const profiles = state.profiles.filter((p) => p.subId !== subId);
  const patch = { profiles, subs: state.subs.filter((x) => x.id !== subId) };
  if (state.activeId === 'auto' ? state.settings.autoPool === subId || profiles.length < 2 : !profiles.some((p) => p.id === state.activeId)) patch.activeId = profiles[0]?.id || null;
  if (state.settings.autoPool === subId) patch.settings = { ...state.settings, autoPool: 'all' };
  await chrome.storage.local.set(patch);
  toast('Subscription removed');
}

async function pingServers(ids) {
  const targets = state.profiles.filter((p) => ids.includes(p.id) && p.address && !isUdp(p)).map((p) => ({ id: p.id, host: p.address, port: Number(p.port) }));
  if (!targets.length) { if (ids.length === 1) toast('UDP server — connect to test it'); return null; }
  $('pingAllBtn').classList.add('spin');
  const r = await send({ type: 'tcping', targets });
  $('pingAllBtn').classList.remove('spin');
  if (!r?.ok) { toast(state.settings.mode === 'external' || helperOk === false ? 'Latency test needs V2Link for Windows' : (r?.error || 'Test failed'), 'err'); return null; }
  await chrome.storage.local.set({ latency: { ...state.latency, ...r.results } });
  return r.results;
}

async function updateSubs() {
  if (!state.subs.length) { toast('No subscriptions yet'); return; }
  $('updateSubsBtn').classList.add('spin');
  const r = await send({ type: 'updateSubs' });
  $('updateSubsBtn').classList.remove('spin');
  toast(r?.ok ? `Updated · ${r.count} servers` : 'Update failed: ' + (r?.error || ''), r?.ok ? 'ok' : 'err');
}

// ---------------- rules ----------------
function renderRules() {
  $('routeNote').textContent = ROUTE_NOTE[state.settings.routing]();
  const q = $('ruleSearch').value.trim().toLowerCase();
  const rules = state.settings.rules.filter((r) => !q || r.domain.includes(q)).sort((a, b) => a.domain.localeCompare(b.domain));
  const box = $('ruleGroups');
  if (!state.settings.rules.length) {
    box.innerHTML = `<div class="empty small-empty">${icon(I.rules)}<b>No Rules Yet</b>Choose which sites use the VPN, go direct, are blocked, or use a specific server.<br>
      <button class="btn filled" id="emptyRule">Add Rule</button></div>`;
    $('emptyRule').onclick = () => openRule(null);
  } else {
    let html = '';
    for (const action of ['proxy', 'direct', 'block']) {
      const items = rules.filter((r) => r.action === action);
      if (!items.length) continue;
      html += `<div class="section-label">${{ proxy: 'Through VPN', direct: 'Direct', block: 'Blocked' }[action]} · ${items.length}</div><div class="group">`;
      for (const r of items) {
        const srv = r.serverId ? serverName(r.serverId) : null;
        const pill = r.serverId ? `<span class="pill server">${esc(srv || 'Missing server')}</span>` : `<span class="pill ${action}">${ACTION_LABEL[action]}</span>`;
        html += `<button class="row rule-row" data-rule="${esc(r.id)}"><img class="favicon" data-dom="${esc(r.domain)}" alt="">
          <span class="row-main"><span class="row-title">${esc(r.domain)}</span>${r.domain === currentHost ? '<span class="row-sub">Current site</span>' : ''}</span>${pill}${icon(I.chev, 'chev')}</button>`;
      }
      html += '</div>';
    }
    box.innerHTML = html || '<div class="empty"><b>No Results</b></div>';
    box.querySelectorAll('img[data-dom]').forEach((img) => setFav(img, img.dataset.dom));
  }
  const have = new Set(state.settings.rules.map((r) => r.domain));
  const chips = QUICK.filter((d) => !have.has(d)).slice(0, 10);
  $('quickAdd').innerHTML = chips.map((d) => `<button class="chip" data-quick="${esc(d)}"><img data-dom="${esc(d)}" alt="">${esc(d)}</button>`).join('');
  $('quickAdd').querySelectorAll('img[data-dom]').forEach((img) => setFav(img, img.dataset.dom));
  $('quickAdd').previousElementSibling.classList.toggle('hidden', !chips.length);
}

async function upsertRule(rule) {
  const rules = state.settings.rules.filter((r) => r.id !== rule.id && r.domain !== rule.domain);
  rules.push(rule);
  await saveSettings({ rules });
}

async function deleteRule(id) {
  await saveSettings({ rules: state.settings.rules.filter((r) => r.id !== id) });
}

async function setSiteAction(v) {
  if (!currentHost) return;
  const own = state.settings.rules.find((r) => r.domain === currentHost);
  if (v === 'auto') { if (own) await deleteRule(own.id); toast(`${currentHost} uses the default`); return; }
  await upsertRule({ id: own?.id || uid(), domain: currentHost, action: v, serverId: v === 'proxy' ? own?.serverId : undefined });
  toast(`${currentHost} → ${ACTION_LABEL[v]}`, v === 'block' ? 'err' : 'ok');
}

// rule sheet
let ruleDraft = null;
function openRule(id, preset = {}) {
  const r = id ? state.settings.rules.find((x) => x.id === id) : null;
  ruleDraft = r ? { ...r } : { id: uid(), domain: preset.domain ?? (currentHost || ''), action: preset.action || 'proxy', serverId: preset.serverId };
  $('ruleTitle').textContent = r ? 'Edit Rule' : 'New Rule';
  $('ruleDomain').value = ruleDraft.domain;
  $('ruleDeleteBox').classList.toggle('hidden', !r);
  renderRuleSheet();
  openSheet('ruleSheet');
  setTimeout(() => { if (!ruleDraft.domain) $('ruleDomain').focus(); }, 320);
}

function renderRuleSheet() {
  const d = ruleDraft;
  setFav($('ruleFav'), cleanDomain($('ruleDomain').value));
  document.querySelectorAll('#ruleAction button').forEach((b) => b.classList.toggle('active', b.dataset.v === d.action));
  $('ruleServerBox').classList.toggle('hidden', d.action !== 'proxy');
  const ext = state.settings.mode !== 'builtin';
  const opts = [{ id: '', name: 'Selected Server', sub: 'Whichever server is connected' },
    ...state.profiles.map((p) => ({ id: p.id, name: p.name, sub: `${KIND_LABEL[kindOf(p)] || p.protocol} · ${p.address}` }))];
  $('ruleServers').innerHTML = opts.map((o) => `<button class="row server${(d.serverId || '') === o.id ? ' active' : ''}" data-srv="${esc(o.id)}" ${ext && o.id ? 'disabled style="opacity:.4"' : ''}>
    <span class="check">${icon(I.check)}</span><span class="row-main"><span class="row-title">${esc(o.name)}</span><span class="row-sub">${esc(o.sub)}</span></span></button>`).join('');
  $('ruleServerNote').textContent = ext ? 'Per-site servers need the built-in engine. With an external app, all VPN sites use that app.' : 'Pick a server to always use for this site, even when another server is selected.';
}

async function saveRule() {
  const domain = cleanDomain($('ruleDomain').value);
  if (!domain || !isValidDomain(domain)) { toast('Enter a valid domain', 'err'); $('ruleDomain').focus(); return; }
  const dup = state.settings.rules.find((r) => r.domain === domain && r.id !== ruleDraft.id);
  if (dup && !confirm(`${domain} already has a rule. Replace it?`)) return;
  await upsertRule({ id: ruleDraft.id, domain, action: ruleDraft.action, serverId: ruleDraft.action === 'proxy' ? (ruleDraft.serverId || undefined) : undefined });
  closeSheets();
  toast('Rule saved', 'ok');
}

// ---------------- server editor ----------------
let edId = null;          // editing profile id, or null for a new server
let edSecurity = 'none';
const F = (n) => $('f_' + n);

function openEditor(id) {
  edId = id;
  const p = id ? state.profiles.find((x) => x.id === id) : null;
  const ob = p ? p.outbound : { protocol: 'vless', settings: { vnext: [{ address: '', port: 443, users: [{ id: '', encryption: 'none' }] }] }, streamSettings: { network: 'tcp', security: 'tls' } };
  const f = V2Parser.fieldsFromOutbound(ob);
  $('edTitle').textContent = p ? 'Server' : 'New Server';
  F('protocol').value = f.protocol;
  F('name').value = p ? p.name : '';
  for (const k of ['address', 'port', 'id', 'encryption', 'alterId', 'password', 'path', 'host', 'serviceName', 'seed', 'sni', 'alpn', 'pbk', 'sid', 'spx']) F(k).value = f[k] ?? '';
  F('flow').value = f.flow || '';
  F('vmessSecurity').value = f.vmessSecurity || 'auto';
  if (![...F('method').options].some((o) => o.value === f.method)) F('method').add(new Option(f.method, f.method));
  F('method').value = f.method;
  F('network').value = ['tcp', 'ws', 'grpc', 'xhttp', 'httpupgrade', 'kcp', 'http'].includes(f.network) ? f.network : 'tcp';
  F('headerType').value = f.headerType || 'none';
  F('grpcMode').value = f.network === 'grpc' ? f.mode : 'gun';
  F('xhttpMode').value = f.network === 'xhttp' ? f.mode : 'auto';
  F('fp').value = f.fp || '';
  F('allowInsecure').checked = !!f.allowInsecure;
  F('pcs').value = f.pcs || '';
  edSecurity = f.security || 'none';
  $('edJson').value = JSON.stringify(ob, null, 2);
  $('edJson').classList.add('hidden');
  $('edJson').dataset.dirty = '';
  const k = p ? kindOf(p) : f.protocol;
  $('edTag').textContent = KIND_LABEL[k] || k;
  $('edTag').className = 'tag ' + k;
  $('edLat').textContent = p ? latText(state.latency[p.id]) : '';
  $('edLat').className = 'lat ' + (p && state.latency[p.id] != null ? latClass(state.latency[p.id]) : '');
  $('edDynamic').classList.toggle('hidden', !p?.dynamicUrl);
  const jsonOnly = isJsonOnly(ob);
  $('edForm').classList.toggle('hidden', jsonOnly);
  $('edJsonNote').classList.toggle('hidden', !jsonOnly);
  $('edJsonToggle').parentElement.classList.toggle('hidden', jsonOnly);
  if (jsonOnly) { $('edJson').classList.remove('hidden'); $('edJson').dataset.dirty = '1'; }
  document.querySelectorAll('#serverSheet [data-lock]').forEach((el) => el.classList.toggle('locked', !!p?.dynamicUrl));
  renderEditorRules();
  updateEditorVisibility();
  $('edBody').scrollTop = 0;
  openSheet('serverSheet');
}

function updateEditorVisibility() {
  const proto = F('protocol').value;
  const net = F('network').value;
  const hdr = F('headerType').value;
  document.querySelectorAll('#serverSheet [data-show]').forEach((el) => {
    const keys = el.dataset.show.split(' ');
    const ok = keys.some((k) => k === proto || (k === 'existing' && edId) || (k === 'new' && !edId));
    el.classList.toggle('hidden', !ok);
  });
  document.querySelectorAll('#serverSheet [data-net]').forEach((el) => {
    const keys = el.dataset.net.split(' ');
    const ok = keys.includes(net) || (keys.includes('tcp-http') && net === 'tcp' && hdr === 'http');
    if (el.tagName === 'OPTION') { el.hidden = !ok; return; }
    el.classList.toggle('hidden', !ok);
  });
  document.querySelectorAll('#serverSheet [data-sec]').forEach((el) => el.classList.toggle('hidden', !el.dataset.sec.split(' ').includes(edSecurity)));
  document.querySelectorAll('#f_security button').forEach((b) => b.classList.toggle('active', b.dataset.v === edSecurity));
  // reality is only valid for vless / trojan
  const realityBtn = document.querySelector('#f_security [data-v=reality]');
  realityBtn.disabled = proto === 'vmess';
}

function renderEditorRules() {
  const box = $('edRules');
  if (!edId) { box.innerHTML = ''; return; }
  const rules = state.settings.rules.filter((r) => r.serverId === edId);
  box.innerHTML = rules.map((r) => `<div class="row rule-row"><img class="favicon" data-dom="${esc(r.domain)}" alt="">
      <span class="row-main"><span class="row-title">${esc(r.domain)}</span></span>
      <button class="mini del" data-unrule="${esc(r.id)}" title="Remove">${icon(I.x)}</button></div>`).join('')
    + `<button class="row link plain" id="edAddSite"><span class="row-main"><span class="row-title">Add Site…</span></span></button>`;
  box.querySelectorAll('img[data-dom]').forEach((img) => setFav(img, img.dataset.dom));
  $('edAddSite').onclick = () => openRule(null, { domain: '', action: 'proxy', serverId: edId });
}

function readEditorFields() {
  const proto = F('protocol').value;
  const net = F('network').value;
  return {
    protocol: proto,
    address: F('address').value.trim(), port: F('port').value.trim(),
    id: F('id').value.trim(), flow: F('flow').value, encryption: F('encryption').value.trim() || 'none',
    alterId: F('alterId').value || 0, vmessSecurity: F('vmessSecurity').value,
    password: F('password').value, method: F('method').value,
    network: net, security: edSecurity,
    sni: F('sni').value.trim(), fp: F('fp').value, alpn: F('alpn').value.trim(), allowInsecure: F('allowInsecure').checked, pcs: F('pcs').value.trim().replace(/[^0-9a-f,]/gi, ''),
    pbk: F('pbk').value.trim(), sid: F('sid').value.trim(), spx: F('spx').value.trim(),
    path: F('path').value.trim(), host: F('host').value.trim(), serviceName: F('serviceName').value.trim(),
    mode: net === 'grpc' ? F('grpcMode').value : F('xhttpMode').value,
    headerType: (net === 'tcp' || net === 'kcp') ? F('headerType').value : 'none',
    seed: F('seed').value.trim(),
  };
}

async function saveEditor() {
  const p = edId ? state.profiles.find((x) => x.id === edId) : null;
  let outbound;
  if ($('edJson').dataset.dirty) {
    try { outbound = JSON.parse($('edJson').value); } catch (e) { toast('Invalid JSON: ' + e.message, 'err'); return; }
    if (!outbound || !outbound.protocol) { toast('JSON must be an outbound with a "protocol"', 'err'); return; }
    delete outbound.tag;
  } else if (p?.dynamicUrl) {
    outbound = p.outbound;
  } else {
    const f = readEditorFields();
    if (!f.address) { toast('Address is required', 'err'); F('address').focus(); return; }
    const port = parseInt(f.port, 10);
    if (!(port > 0 && port < 65536)) { toast('Port must be 1–65535', 'err'); F('port').focus(); return; }
    if ((f.protocol === 'vless' || f.protocol === 'vmess') && !/^[0-9a-f-]{8,}$/i.test(f.id)) { toast('Enter a valid UUID', 'err'); F('id').focus(); return; }
    if ((f.protocol === 'trojan' || f.protocol === 'shadowsocks') && !f.password) { toast('Password is required', 'err'); F('password').focus(); return; }
    if (f.security === 'reality' && !f.pbk) { toast('Reality needs a public key', 'err'); F('pbk').focus(); return; }
    outbound = V2Parser.outboundFromFields(f, p?.outbound);
  }
  const srv = V2Parser.endpointOf(outbound);
  const name = F('name').value.trim() || (p && isJsonOnly(outbound) ? p.name : '') || `${srv.address}:${srv.port}`;
  const base = p ? { ...p } : { id: uid(), kind: undefined };
  const updated = {
    ...base, name, outbound, protocol: outbound.protocol === 'hysteria' ? 'hysteria2' : outbound.protocol, address: srv.address || '', port: srv.port || '',
    kind: p?.kind === 'outline' ? 'outline' : (outbound.protocol === 'shadowsocks' ? 'ss' : outbound.protocol === 'hysteria' ? 'hysteria2' : outbound.protocol),
  };
  if (!p?.dynamicUrl) updated.link = V2Parser.toLink(updated);
  const profiles = p ? state.profiles.map((x) => (x.id === p.id ? updated : x)) : [...state.profiles, updated];
  const patch = { profiles };
  if (!state.activeId) patch.activeId = updated.id;
  await chrome.storage.local.set(patch);
  closeSheets();
  toast(p ? 'Server saved' : 'Server added', 'ok');
}

// ---------------- connection ----------------
function setBusy(on, text) {
  busy = on;
  $('power').classList.toggle('busy', on);
  if (on) { $('stateLabel').textContent = text; $('stateLabel').className = 'state'; $('stateSub').textContent = 'Please wait…'; }
}

async function connect() {
  if (!state.activeId) { toast('Add a server first', 'err'); go('servers'); openAdd(); return; }
  showAlert('');
  lastTest = null;
  setBusy(true, 'Connecting…');
  const r = await send({ type: 'connect', id: state.activeId });
  setBusy(false);
  await load();
  if (!r?.ok) {
    showAlert(r?.error || 'Unknown error');
    toast('Connection failed', 'err');
    if (/not installed|no engine|native messaging host/i.test(r?.error || '')) { helperOk = false; renderHome(); }
    return;
  }
  if (r.port && Number(r.port) !== Number(state.settings.port)) toast(`Port ${state.settings.port} is busy — using ${r.port}`);
  runTest();
}

async function disconnect() {
  showAlert('');
  setBusy(true, 'Disconnecting…');
  await send({ type: 'disconnect' });
  setBusy(false);
  lastTest = null;
  await load();
}

async function runTest() {
  if (!state.connected) return;
  ['sIp', 'sLoc', 'sPing'].forEach((k) => { $(k).textContent = '…'; });
  lastTest = await send({ type: 'test' });
  if (!lastTest.ok) toast('Connectivity test failed: ' + lastTest.error, 'err');
  renderHome();
}

async function checkHelper() {
  const r = await send({ type: 'hostPing' });
  helperOk = !!(r && r.ok && r.xray);
  $('helperName').textContent = r?.ok && r.desktop ? 'V2Link for Windows' : r?.ok ? 'V2Link Helper' : 'Engine';
  $('helperStatus').textContent = r?.ok ? (r.xray ? (r.desktop ? 'Connected' : 'Installed') : 'Xray missing') : 'Not Installed';
  $('helperStatus').className = 'row-value ' + (helperOk ? 'good' : 'bad');
  $('helperIcon').className = 'row-icon ' + (helperOk ? 'green' : 'gray');
  $('helperVer').textContent = r?.ok && r.version ? (r.desktop && r.app ? `App ${r.app.split('+')[0]} · ` : '') + r.version.split('(')[0].trim() : (r?.ok ? '' : 'Install V2Link for Windows or the Helper');
  renderHome();
}

// ---------------- import ----------------
function openAdd() {
  $('importMsg').textContent = '';
  openSheet('addSheet');
  setTimeout(() => $('input').focus(), 320);
}

async function fetchText(url) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 15000);
  try {
    const r = await fetch(url, { cache: 'no-store', signal: ctrl.signal });
    if (!r.ok) throw new Error('HTTP ' + r.status);
    return await r.text();
  } catch (e) {
    throw new Error(e.name === 'AbortError' ? 'Request timed out' : e.message);
  } finally { clearTimeout(timer); }
}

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
        const r = await send({ type: 'addSub', url: l });
        if (!r?.ok) throw new Error(r?.error || 'Subscription failed');
        subsAdded += r.count; errors.push(...(r.errors || []));
      } else plain.push(l);
    } catch (e) { errors.push(`${e.message} — ${l.slice(0, 36)}…`); }
  }
  if (plain.length) { const r = V2Parser.parseInput(plain.join('\n')); profiles.push(...r.profiles); errors.push(...r.errors); }
  await addProfiles(profiles);
  $('sheetAdd').disabled = false;
  finishImport(profiles.length + subsAdded, errors);
}

async function addProfiles(list) {
  if (!list.length) return;
  const cur = (await chrome.storage.local.get('profiles')).profiles || [];
  for (const p of list) p.id = uid();
  const patch = { profiles: cur.concat(list) };
  if (!state.activeId || !cur.some((p) => p.id === state.activeId)) patch.activeId = list[0].id;
  await chrome.storage.local.set(patch);
}

function finishImport(n, errors) {
  const msg = $('importMsg');
  msg.className = 'import-msg ' + (n ? (errors.length ? 'warn' : 'ok') : 'err');
  msg.textContent = (n ? `Added ${n} server${n > 1 ? 's' : ''}.` : 'No servers were added.') + (errors.length ? '\n' + errors.slice(0, 5).join('\n') : '');
  if (n) {
    $('input').value = '';
    toast(`Added ${n} server${n > 1 ? 's' : ''}`, 'ok');
    if (!errors.length) setTimeout(() => { closeSheets(); go('servers'); }, 600);
  }
}

async function importFiles(files) {
  const profiles = []; const errors = [];
  for (const f of files) {
    const t = await f.text();
    if (await maybeRestore(t)) return;
    const r = V2Parser.parseInput(t);
    profiles.push(...r.profiles); errors.push(...r.errors);
  }
  await addProfiles(profiles);
  finishImport(profiles.length, errors);
}

// ---------------- backup ----------------
async function exportBackup() {
  const data = await chrome.storage.local.get(['profiles', 'subs', 'settings', 'activeId']);
  const blob = new Blob([JSON.stringify({ v2link_backup: 1, exportedAt: new Date().toISOString(), ...data }, null, 2)], { type: 'application/json' });
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = `v2link-backup-${new Date().toISOString().slice(0, 10)}.json`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 5000);
  toast('Backup saved', 'ok');
}

async function maybeRestore(text) {
  let j;
  try { j = JSON.parse(text); } catch (e) { return false; }
  if (!j || j.v2link_backup !== 1) return false;
  if (!confirm(`Restore ${j.profiles?.length || 0} servers, rules and settings from this backup? Current data will be replaced.`)) return true;
  await chrome.storage.local.set({
    profiles: j.profiles || [], subs: j.subs || [],
    settings: normalizeSettings(j.settings),
    activeId: j.activeId || j.profiles?.[0]?.id || null,
  });
  closeSheets();
  toast('Backup restored', 'ok');
  return true;
}

function pickFile() {
  // A file dialog closes extension popups, so pick files from a full tab.
  if (!isTab) chrome.tabs.create({ url: chrome.runtime.getURL('popup.html?tab=1#add') });
  else $('file').click();
}

// ---------------- events ----------------
$('power').addEventListener('click', () => {
  if (busy) return;
  if (state.connected) { disconnect(); return; }
  // Dynamic Outline keys are re-fetched on connect: make sure we may reach that site (asked once).
  const p = state.profiles.find((x) => x.id === state.activeId);
  const origins = p?.dynamicUrl ? V2Common.originsFromUrls([p.dynamicUrl]) : [];
  (origins.length ? chrome.permissions.request({ origins }).catch(() => false) : Promise.resolve(true)).then(() => connect());
});
document.querySelectorAll('[data-go]').forEach((b) => b.addEventListener('click', () => go(b.dataset.go)));
$('helpBtn').onclick = $('guideBtn').onclick = $('setupBtn').onclick = () => chrome.tabs.create({ url: chrome.runtime.getURL('welcome.html') });
$('privacyBtn').onclick = () => chrome.tabs.create({ url: chrome.runtime.getURL('privacy.html') });
$('devBtn').onclick = () => chrome.tabs.create({ url: V2Common.SITE_URL });
$('shortcutBtn').onclick = () => chrome.tabs.create({ url: 'chrome://extensions/shortcuts' });

for (const id of ['routeSeg', 'routeSeg2']) {
  document.querySelectorAll(`#${id} button`).forEach((b) => b.addEventListener('click', () => {
    const patch = { routing: b.dataset.v };
    if (b.dataset.v === 'bypass-country' && !state.settings.country) {
      const g = guessCountry();
      if (COUNTRIES.some(([c]) => c === g)) patch.country = g;
    }
    saveSettings(patch);
    if (b.dataset.v === 'bypass-country' && !(patch.country || state.settings.country)) toast('Pick a country below');
  }));
}
document.querySelectorAll('.country-select').forEach((sel) => sel.addEventListener('change', () => {
  if (!sel.value) return;
  saveSettings({ country: sel.value });
  toast(`${countryName(sel.value)} sites go direct`, 'ok');
}));
document.querySelectorAll('#siteSeg button').forEach((b) => b.addEventListener('click', () => setSiteAction(b.dataset.v)));
const setAdblock = async (on) => { await saveSettings({ adblock: on }); toast(on ? 'Ad blocking on' : 'Ad blocking off', on ? 'ok' : ''); };
$('adblock').addEventListener('change', (e) => setAdblock(e.target.checked));
$('adblock2').addEventListener('change', (e) => setAdblock(e.target.checked));
$('adHide').addEventListener('change', (e) => {
  if (!e.target.checked) { saveSettings({ adHide: false }); return; }
  chrome.permissions.request({ origins: ['*://*/*'] }).catch(() => false).then((ok) => {
    if (ok) { saveSettings({ adHide: true }); toast('Empty ad spaces will be hidden', 'ok'); }
    else { e.target.checked = false; toast('Access to all sites is needed for this', 'err'); }
  });
});

// servers
$('search').addEventListener('input', renderServers);
document.querySelectorAll('#sortSeg button').forEach((b) => b.addEventListener('click', () => {
  sortMode = b.dataset.v;
  try { localStorage.setItem('v2link-sort', sortMode); } catch (e) { /* ignore */ }
  if (sortMode === 'latency' && !Object.keys(state.latency).length) pingServers(state.profiles.map((p) => p.id));
  renderServers();
}));
$('addBtn').onclick = openAdd;
$('pingAllBtn').onclick = () => pingServers(state.profiles.map((p) => p.id));
$('updateSubsBtn').onclick = $('updateSubsBtn2').onclick = () => {
  const origins = V2Common.originsFromUrls(state.subs.map((s) => s.url));
  const ask = origins.length ? chrome.permissions.request({ origins }).catch(() => false) : Promise.resolve(true);
  ask.then(() => updateSubs());
};
$('serverGroups').addEventListener('change', (e) => {
  if (e.target.id === 'autoPool') saveSettings({ autoPool: e.target.value });
});
$('serverGroups').addEventListener('click', (e) => {
  if (e.target.closest('select, a')) return;
  const sd = e.target.closest('[data-sub]');
  if (sd) { removeSub(sd.dataset.sub); return; }
  const row = e.target.closest('.server');
  if (!row) return;
  const id = row.dataset.id;
  const act = e.target.closest('[data-act]')?.dataset.act;
  if (act === 'ping') pingServers([id]);
  else if (act === 'edit') openEditor(id);
  else if (act === 'del') deleteServer(id);
  else selectServer(id);
});
$('serverGroups').addEventListener('contextmenu', (e) => {
  const row = e.target.closest('.server:not(.auto-row)');
  if (row) { e.preventDefault(); openEditor(row.dataset.id); }
});

// rules page
$('addRuleBtn').onclick = () => openRule(null, { domain: '' });
$('ruleSearch').addEventListener('input', renderRules);
$('ruleGroups').addEventListener('click', (e) => { const r = e.target.closest('[data-rule]'); if (r) openRule(r.dataset.rule); });
$('quickAdd').addEventListener('click', async (e) => {
  const c = e.target.closest('[data-quick]');
  if (!c) return;
  await upsertRule({ id: uid(), domain: c.dataset.quick, action: 'proxy' });
  toast(`${c.dataset.quick} → VPN`, 'ok');
});

// rule sheet
$('ruleDomain').addEventListener('input', () => setFav($('ruleFav'), cleanDomain($('ruleDomain').value)));
document.querySelectorAll('#ruleAction button').forEach((b) => b.addEventListener('click', () => { ruleDraft.action = b.dataset.v; renderRuleSheet(); }));
$('ruleServers').addEventListener('click', (e) => {
  const b = e.target.closest('[data-srv]');
  if (!b || b.disabled) return;
  ruleDraft.serverId = b.dataset.srv || undefined;
  renderRuleSheet();
});
$('ruleSave').onclick = saveRule;
$('ruleDomain').addEventListener('keydown', (e) => { if (e.key === 'Enter') saveRule(); });
$('ruleDelete').onclick = async () => { await deleteRule(ruleDraft.id); closeSheets(); toast('Rule deleted'); };

// server editor
$('manualBtn').onclick = () => openEditor(null);
['protocol', 'network', 'headerType'].forEach((k) => F(k).addEventListener('change', updateEditorVisibility));
F('protocol').addEventListener('change', () => {
  const k = F('protocol').value === 'shadowsocks' ? 'ss' : F('protocol').value;
  $('edTag').textContent = KIND_LABEL[k]; $('edTag').className = 'tag ' + k;
  if (F('protocol').value === 'vmess' && edSecurity === 'reality') edSecurity = 'tls';
  updateEditorVisibility();
});
document.querySelectorAll('#f_security button').forEach((b) => b.addEventListener('click', () => { if (!b.disabled) { edSecurity = b.dataset.v; updateEditorVisibility(); } }));
$('genUuid').onclick = () => { F('id').value = uid(); };
$('edSave').onclick = saveEditor;
$('edJsonToggle').onclick = () => {
  const ta = $('edJson');
  if (ta.classList.contains('hidden')) {
    if (!ta.dataset.dirty) {
      const p = edId ? state.profiles.find((x) => x.id === edId) : null;
      try { ta.value = JSON.stringify(p?.dynamicUrl ? p.outbound : V2Parser.outboundFromFields(readEditorFields(), p?.outbound), null, 2); } catch (e) { /* keep */ }
    }
    ta.classList.remove('hidden');
    ta.focus();
  } else ta.classList.add('hidden');
};
$('edJson').addEventListener('input', () => { $('edJson').dataset.dirty = '1'; });
$('edPing').onclick = async () => {
  $('edLat').textContent = '…';
  const r = await pingServers([edId]);
  const v = r?.[edId];
  $('edLat').textContent = latText(v); $('edLat').className = 'lat ' + (v != null ? latClass(v) : '');
};
$('edCopy').onclick = async () => {
  const p = state.profiles.find((x) => x.id === edId);
  try { await navigator.clipboard.writeText(V2Parser.toLink(p)); toast('Link copied', 'ok'); } catch (e) { toast('Could not copy', 'err'); }
};
$('edQr').onclick = () => {
  const p = state.profiles.find((x) => x.id === edId);
  if (!p) return;
  const text = V2Parser.toLink(p);
  try { $('qrBox').innerHTML = V2QR.svg(text, { ecl: text.length > 600 ? 'L' : 'M' }); } catch (e) { toast(e.message, 'err'); return; }
  $('qrTitle').textContent = p.name;
  $('qrCopy').onclick = async () => { try { await navigator.clipboard.writeText(text); toast('Link copied', 'ok'); } catch (e) { toast('Could not copy', 'err'); } };
  openSheet('qrSheet');
};
$('edDuplicate').onclick = async () => {
  const p = state.profiles.find((x) => x.id === edId);
  const copy = { ...JSON.parse(JSON.stringify(p)), id: uid(), name: p.name + ' Copy', subId: undefined };
  await chrome.storage.local.set({ profiles: [...state.profiles, copy] });
  closeSheets();
  toast('Duplicated', 'ok');
};
$('edDelete').onclick = async () => { if (await deleteServer(edId)) closeSheets(); };
$('edRules').addEventListener('click', async (e) => {
  const b = e.target.closest('[data-unrule]');
  if (!b) return;
  await saveSettings({ rules: state.settings.rules.map((r) => (r.id === b.dataset.unrule ? { ...r, serverId: undefined } : r)) });
});

// add sheet
document.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', closeSheets));
$('sheetBackdrop').onclick = closeSheets;
$('sheetAdd').onclick = () => {
  const text = $('input').value;
  const origins = V2Common.originsFromText(text);
  const ask = origins.length ? chrome.permissions.request({ origins }).catch(() => false) : Promise.resolve(true);
  ask.then((ok) => {
    if (!ok) toast('Allow access so V2Link can download that link', 'err');
    importText(text);
  });
};
$('pasteBtn').onclick = async () => {
  try { $('input').value = await navigator.clipboard.readText(); $('input').focus(); }
  catch (e) { toast('Clipboard access was blocked', 'err'); }
};
$('fileBtn').onclick = pickFile;
$('importBackupBtn').onclick = pickFile;
$('file').addEventListener('change', (e) => { importFiles(e.target.files); e.target.value = ''; });
const drop = $('drop');
drop.addEventListener('dragover', (e) => { e.preventDefault(); drop.classList.add('drag'); });
drop.addEventListener('dragleave', () => drop.classList.remove('drag'));
drop.addEventListener('drop', (e) => { e.preventDefault(); drop.classList.remove('drag'); if (e.dataTransfer.files.length) importFiles(e.dataTransfer.files); });

// settings
document.querySelectorAll('#engineSeg button').forEach((b) => b.addEventListener('click', () => { saveSettings({ mode: b.dataset.v }); if (b.dataset.v === 'builtin') checkHelper(); }));
document.querySelectorAll('#themeSeg button').forEach((b) => b.addEventListener('click', () => { setTheme(b.dataset.v); saveSettings({ theme: b.dataset.v }); }));
$('port').addEventListener('change', (e) => {
  const v = parseInt(e.target.value, 10);
  if (v > 0 && v < 65536) saveSettings({ port: v }); else { toast('Invalid port', 'err'); e.target.value = state.settings.port; }
});
for (const id of ['autoConnect', 'webrtc', 'autoUpdate', 'fragment', 'mux']) {
  $(id).addEventListener('change', (e) => saveSettings({ [id]: e.target.checked }));
}
const RANGE = /^\d{1,4}(-\d{1,4})?$/;
for (const id of ['fragLength', 'fragInterval']) {
  $(id).addEventListener('change', (e) => {
    const v = e.target.value.trim();
    if (RANGE.test(v)) saveSettings({ [id]: v }); else { toast('Use a number or range, e.g. 100-200', 'err'); e.target.value = state.settings[id]; }
  });
}
$('fragPackets').addEventListener('change', (e) => saveSettings({ fragPackets: e.target.value }));
$('logLevel').addEventListener('change', (e) => saveSettings({ logLevel: e.target.value }));
$('muxConcurrency').addEventListener('change', (e) => {
  const v = parseInt(e.target.value, 10);
  if (v >= 1 && v <= 1024) saveSettings({ muxConcurrency: v }); else { toast('Use 1–1024', 'err'); e.target.value = state.settings.muxConcurrency; }
});
$('exportBtn').onclick = exportBackup;
$('clearBtn').onclick = async () => {
  if (!state.profiles.length || !ask('Delete all servers and subscriptions? This cannot be undone.')) return;
  if (state.connected) await disconnect();
  await chrome.storage.local.set({ profiles: [], subs: [], activeId: null, latency: {} });
  toast('All servers deleted');
};
$('logBtn').onclick = async () => {
  const r = await send({ type: 'log' });
  const c = $('console');
  c.classList.remove('hidden');
  c.textContent = r?.ok ? (r.log || '(log is empty)') : (r?.error || 'V2Link for Windows is not available');
};

function renderSettings() {
  const s = state.settings;
  document.querySelectorAll('#engineSeg button').forEach((b) => b.classList.toggle('active', b.dataset.v === s.mode));
  document.querySelectorAll('#themeSeg button').forEach((b) => b.classList.toggle('active', b.dataset.v === s.theme));
  const setVal = (id, v) => { if (document.activeElement !== $(id)) $(id).value = v; };
  setVal('port', s.port); setVal('fragLength', s.fragLength); setVal('fragInterval', s.fragInterval); setVal('muxConcurrency', s.muxConcurrency);
  $('fragPackets').value = s.fragPackets; $('logLevel').value = s.logLevel;
  for (const id of ['autoConnect', 'webrtc', 'autoUpdate', 'fragment', 'mux']) $(id).checked = !!s[id];
  $('adblock2').checked = !!s.adblock;
  $('adHide').checked = !!s.adHide;
  document.querySelectorAll('[data-dep]').forEach((el) => el.classList.toggle('hidden', !s[el.dataset.dep]));
  $('engineNote').textContent = s.mode === 'builtin'
    ? 'Runs Xray locally through V2Link for Windows. Only this browser is routed; other apps are not affected.'
    : 'Uses a proxy app that is already running (v2rayN, Nekoray, Hiddify). Set the port to its SOCKS port — v2rayN uses 10808.';
  const subs = state.subs.length;
  const last = Math.max(0, ...state.subs.map((x) => x.updatedAt || 0));
  $('subsInfo').textContent = subs ? `${subs} · ${last ? new Date(last).toLocaleString([], { dateStyle: 'short', timeStyle: 'short' }) : 'never'}` : 'None';
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && document.querySelector('.sheet.open')) { e.preventDefault(); closeSheets(); }
});
chrome.storage.onChanged.addListener((ch, area) => {
  if (area !== 'local' || busy) return;
  load().then(() => { if (sheetOpen('serverSheet')) renderEditorRules(); if (sheetOpen('ruleSheet')) renderRuleSheet(); });
});

// ---------------- init ----------------
(async () => {
  $('version').textContent = chrome.runtime.getManifest().version;
  try {
    const c = (await chrome.commands.getAll()).find((x) => x.name === 'toggle-connection');
    $('shortcut').textContent = c?.shortcut || 'Not set';
  } catch (e) { /* ignore */ }
  try {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    currentHost = isTab ? '' : siteHost(tab?.url || '');
  } catch (e) { currentHost = ''; }
  await load();
  if (location.hash === '#add') { go('servers'); openAdd(); }
  if (state.connected) runTest();
  if (state.settings.mode === 'builtin') checkHelper();
})();
