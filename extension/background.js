importScripts('common.js', 'parser.js');
const { DEFAULT_SETTINGS, HELPER_HOST, buildPac, normalizeSettings } = V2Common;

// ======================= engine (V2Link for Windows, through native messaging) =======================
// A persistent port keeps the service worker alive while connected.
let port = null;
let seq = 0;
const pending = new Map();

function getPort() {
  if (port) return port;
  port = chrome.runtime.connectNative(HELPER_HOST);
  port.onMessage.addListener((m) => {
    const cb = pending.get(m.id);
    if (cb) { pending.delete(m.id); cb(m); }
  });
  port.onDisconnect.addListener(() => {
    const err = chrome.runtime.lastError?.message || 'V2Link for Windows disconnected';
    port = null;
    for (const [, cb] of pending) cb({ ok: false, error: friendlyHelperError(err) });
    pending.clear();
    onHelperLost();
  });
  return port;
}

function friendlyHelperError(err) {
  if (/not found/i.test(err)) return 'V2Link for Windows not found. Download it, open it once, or switch Engine to “External App” in Settings.';
  if (/forbidden/i.test(err)) return 'V2Link for Windows does not allow this extension yet. Update V2Link for Windows and open it once.';
  return err;
}

function hostCall(msg, timeout = 12000) {
  return new Promise((resolve) => {
    let p;
    try { p = getPort(); } catch (e) { resolve({ ok: false, error: e.message }); return; }
    const id = ++seq;
    pending.set(id, resolve);
    setTimeout(() => { if (pending.has(id)) { pending.delete(id); resolve({ ok: false, error: 'V2Link for Windows did not answer' }); } }, timeout);
    try { p.postMessage({ ...msg, id }); } catch (e) { pending.delete(id); resolve({ ok: false, error: e.message }); }
  });
}

// ======================= state =======================
async function getState() {
  const s = await chrome.storage.local.get(['profiles', 'subs', 'activeId', 'settings', 'connected']);
  return {
    profiles: s.profiles || [],
    subs: s.subs || [],
    activeId: s.activeId || null,
    settings: normalizeSettings(s.settings),
    connected: !!s.connected,
  };
}

// servers used by "Auto · Best Server"
function poolOf(st) {
  const from = st.settings.autoPool || 'all';
  return st.profiles.filter((p) => from === 'all' || (from === 'mine' ? !p.subId : p.subId === from));
}

// ======================= proxy =======================
// port: the local port Xray really listens on (it may differ from settings.port when that one is busy)
async function applyProxy(settings, port) {
  if (port == null) port = (await chrome.storage.local.get('activePort')).activePort || settings.port;
  await chrome.proxy.settings.set({ value: { mode: 'pac_script', pacScript: { data: buildPac({ ...settings, port }) } }, scope: 'regular' });
  if (settings.webrtc) {
    try { await chrome.privacy.network.webRTCIPHandlingPolicy.set({ value: 'disable_non_proxied_udp' }); } catch (e) { /* ignore */ }
  } else {
    try { await chrome.privacy.network.webRTCIPHandlingPolicy.clear({}); } catch (e) { /* ignore */ }
  }
}

async function clearProxy() {
  await chrome.proxy.settings.clear({ scope: 'regular' });
  try { await chrome.privacy.network.webRTCIPHandlingPolicy.clear({}); } catch (e) { /* ignore */ }
}

function setBadge(on) {
  chrome.action.setBadgeText({ text: on ? 'ON' : '' });
  chrome.action.setBadgeBackgroundColor({ color: on ? '#34c759' : '#8e8e93' });
  chrome.action.setTitle({ title: on ? 'V2Link — Connected' : 'V2Link — Not connected' });
  chrome.action.setIcon({
    path: on ? { 16: 'icons/on16.png', 32: 'icons/on32.png' } : { 16: 'icons/icon16.png', 32: 'icons/icon32.png' },
  }).catch(() => {});
}

// ======================= ad blocking =======================
async function applyAdblock(on, hide) {
  try {
    // Network blocking needs no host access.
    await chrome.declarativeNetRequest.updateEnabledRulesets(on ? { enableRulesetIds: ['ads'] } : { disableRulesetIds: ['ads'] });
    // Hiding leftover ad boxes is optional and only runs if the user granted access to all sites.
    const granted = await chrome.permissions.contains({ origins: ['*://*/*'] });
    on = on && hide && granted;
    const existing = await chrome.scripting.getRegisteredContentScripts({ ids: ['adhide'] });
    if (on && !existing.length) {
      await chrome.scripting.registerContentScripts([{ id: 'adhide', matches: ['<all_urls>'], css: ['adhide.css'], allFrames: true, runAt: 'document_start' }]);
    } else if (!on && existing.length) {
      await chrome.scripting.unregisterContentScripts({ ids: ['adhide'] });
    }
  } catch (e) { console.warn('adblock', e); }
}

async function applyBlockRules(rules) {
  const domains = [...new Set((rules || []).filter((r) => r.action === 'block').map((r) => r.domain))];
  try {
    await chrome.declarativeNetRequest.updateDynamicRules({
      removeRuleIds: [100],
      addRules: domains.length ? [{
        id: 100, priority: 2, action: { type: 'block' },
        condition: { requestDomains: domains, resourceTypes: ['main_frame', 'sub_frame', 'script', 'image', 'xmlhttprequest', 'media', 'stylesheet', 'font', 'ping', 'websocket', 'object', 'other'] },
      }] : [],
    });
  } catch (e) { console.warn('block rules', e); }
}

// Xray options from settings: per-site servers, fragment, mux
function engineOptions(st, activeId) {
  const s = st.settings;
  const byServer = new Map();
  for (const r of s.rules) {
    if (r.action !== 'proxy' || !r.serverId || r.serverId === activeId) continue;
    const p = st.profiles.find((x) => x.id === r.serverId);
    if (!p) continue;
    if (!byServer.has(p.id)) byServer.set(p.id, { tag: 'srv-' + byServer.size, outbound: p.outbound, domains: [] });
    byServer.get(p.id).domains.push(r.domain);
  }
  return {
    adblock: s.adblock,
    logLevel: s.logLevel,
    mux: s.mux ? { concurrency: s.muxConcurrency } : null,
    fragment: s.fragment ? { packets: s.fragPackets, length: s.fragLength, interval: s.fragInterval } : null,
    extra: [...byServer.values()],
  };
}

// ======================= connect / disconnect =======================
let connecting = false;

async function refreshDynamic(profile) {
  // Outline dynamic key (ssconf): fetch the current server; keep the cached one on failure.
  if (!profile.dynamicUrl) return false;
  try {
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), 8000);
    const res = await fetch(profile.dynamicUrl, { cache: 'no-store', signal: ctrl.signal });
    clearTimeout(timer);
    const fresh = V2Parser.parseOutlineDynamic(await res.text(), profile.name);
    Object.assign(profile, { outbound: fresh.outbound, address: fresh.address, port: fresh.port });
    return true;
  } catch (e) { console.warn('ssconf refresh failed', e); return false; }
}

const PORT_BUSY = /already in use|only one usage|address already|bind:/i;

// Starts Xray. If the chosen port is taken (V2Link for Windows or v2rayN often use 10808), tries the next free ones.
async function startEngine(st, profile, pool) {
  const base = Number(st.settings.port) || 10808;
  let last = { ok: false, error: 'Xray failed to start' };
  for (const port of [base, base + 10, base + 11, base + 12].filter((p) => p < 65536)) {
    let config;
    try { config = V2Parser.buildXrayConfig(profile && profile.outbound, port, { ...engineOptions(st, profile ? profile.id : 'auto'), pool }); }
    catch (e) { return { ok: false, error: e.message }; }
    const r = await hostCall({ cmd: 'start', config: JSON.stringify(config, null, 2) }, 15000);
    if (r.ok) return { ok: true, port };
    last = r;
    if (!PORT_BUSY.test(r.error || '')) break;
  }
  return last;
}

async function connect(id) {
  const st = await getState();
  const want = id || st.activeId;
  let profile = null, pool = null;
  if (want === 'auto') {
    pool = poolOf(st).map((p) => p.outbound);
    if (!pool.length) return { ok: false, error: 'No servers to choose from. Add servers, or pick another group for Auto.' };
  } else {
    profile = st.profiles.find((p) => p.id === want);
    if (!profile) return { ok: false, error: 'No server selected.' };
    if (await refreshDynamic(profile)) await chrome.storage.local.set({ profiles: st.profiles });
  }

  let port = Number(st.settings.port);
  if (st.settings.mode === 'builtin') {
    const r = await startEngine(st, profile, pool);
    if (!r.ok) {
      await chrome.storage.local.set({ connected: false, connectedAt: null });
      setBadge(false);
      return { ok: false, error: r.error || 'Xray failed to start' };
    }
    port = r.port;
  }
  await applyProxy(st.settings, port);
  await chrome.storage.local.set({ connected: true, activeId: want, connectedAt: Date.now(), activePort: port });
  setBadge(true);
  return { ok: true, port };
}

async function disconnect() {
  await clearProxy();
  await chrome.storage.local.set({ connected: false, connectedAt: null });
  setBadge(false);
  if (port) await hostCall({ cmd: 'stop' });
  return { ok: true };
}

async function toggle() {
  const st = await getState();
  if (st.connected) return disconnect();
  connecting = true;
  try { return await connect(); } finally { connecting = false; }
}

async function onHelperLost() {
  const st = await getState();
  if (st.connected && st.settings.mode === 'builtin' && !connecting) setTimeout(() => restore(), 1500);
}

async function restore(atStartup = false) {
  const st = await getState();
  if (!st.connected) { setBadge(false); return; }
  if (atStartup && !st.settings.autoConnect) { await disconnect(); return; }
  if (connecting) return;
  connecting = true;
  try {
    if (st.settings.mode === 'builtin') {
      const s = await hostCall({ cmd: 'status' });
      if (s.ok && s.running) { await applyProxy(st.settings); setBadge(true); return; }
    } else {
      await applyProxy(st.settings); setBadge(true); return;
    }
    const r = await connect(st.activeId);
    if (!r.ok) { await clearProxy(); await chrome.storage.local.set({ connected: false, connectedAt: null }); setBadge(false); }
  } finally { connecting = false; }
}

// React to settings changes.
const ENGINE_KEYS = ['mode', 'port', 'autoPool', 'adblock', 'fragment', 'fragPackets', 'fragLength', 'fragInterval', 'mux', 'muxConcurrency', 'logLevel'];
const serverRuleKey = (s) => JSON.stringify(s.rules.filter((r) => r.action === 'proxy' && r.serverId).map((r) => [r.domain, r.serverId]));
chrome.storage.onChanged.addListener(async (ch, area) => {
  if (area !== 'local' || !ch.settings) return;
  const a = normalizeSettings(ch.settings.oldValue);
  const b = normalizeSettings(ch.settings.newValue);
  if (a.adblock !== b.adblock || a.adHide !== b.adHide) applyAdblock(b.adblock, b.adHide);
  if (a.autoUpdate !== b.autoUpdate) scheduleSubs(b.autoUpdate);
  if (JSON.stringify(a.rules) !== JSON.stringify(b.rules)) applyBlockRules(b.rules);
  const st = await getState();
  if (!st.connected || connecting) return;
  const engineChanged = ENGINE_KEYS.some((k) => a[k] !== b[k]) || (b.mode === 'builtin' && serverRuleKey(a) !== serverRuleKey(b));
  if (engineChanged) {
    connecting = true;
    try {
      if (a.mode === 'builtin' && b.mode !== 'builtin' && port) await hostCall({ cmd: 'stop' });
      const r = await connect();
      if (!r.ok) await disconnect();
    } finally { connecting = false; }
  } else {
    await applyProxy(b);
  }
});

// ======================= subscriptions =======================
async function fetchText(url, ms = 15000) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), ms);
  try {
    const r = await fetch(url, { cache: 'no-store', signal: ctrl.signal });
    if (!r.ok) throw new Error('HTTP ' + r.status);
    return await r.text();
  } catch (e) {
    throw new Error(e.name === 'AbortError' ? 'Request timed out' : e.message);
  } finally { clearTimeout(timer); }
}

// subscription-userinfo: upload=…; download=…; total=…; expire=… (bytes, unix seconds)
function subMeta(res) {
  const h = (k) => (res && res.headers && res.headers.get(k)) || '';
  const meta = {};
  const info = h('subscription-userinfo');
  if (info) {
    const kv = Object.fromEntries(info.split(/[;,]/).map((x) => x.trim().split('=')).filter((x) => x.length === 2).map(([k, v]) => [k.trim().toLowerCase(), Number(v)]));
    meta.usage = { upload: kv.upload || 0, download: kv.download || 0, total: kv.total || 0, expire: kv.expire || 0 };
  }
  const support = h('support-url') || h('profile-web-page-url');
  if (/^https?:\/\//i.test(support)) meta.support = support;
  const every = parseInt(h('profile-update-interval'), 10);
  if (every > 0) meta.interval = every;
  return meta;
}

async function fetchSub(url) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 15000);
  try {
    const res = await fetch(url, { cache: 'no-store', signal: ctrl.signal });
    if (!res.ok) throw new Error('HTTP ' + res.status);
    return { res, text: await res.text() };
  } catch (e) {
    throw new Error(e.name === 'AbortError' ? 'Request timed out' : e.message);
  } finally { clearTimeout(timer); }
}

function subName(url, res) {
  // Many panels send a Profile-Title header (sometimes base64:…)
  let t = res?.headers?.get?.('profile-title') || '';
  if (t.startsWith('base64:')) { try { t = V2Parser.b64decode(t.slice(7)); } catch (e) { t = ''; } }
  if (t) return t;
  try { return new URL(url).hostname; } catch (e) { return 'Subscription'; }
}

async function addSub(url) {
  const st = await getState();
  if (st.subs.some((s) => s.url === url)) return updateSubs([url]);
  let res, text;
  try { ({ res, text } = await fetchSub(url)); } catch (e) { return { ok: false, error: e.message }; }
  const parsed = V2Parser.parseInput(text);
  if (!parsed.profiles.length) return { ok: false, error: parsed.errors[0] || 'Subscription is empty' };
  const sub = { id: crypto.randomUUID(), url, name: subName(url, res), updatedAt: Date.now(), ...subMeta(res) };
  for (const p of parsed.profiles) { p.id = crypto.randomUUID(); p.subId = sub.id; }
  const patch = { subs: [...st.subs, sub], profiles: [...st.profiles, ...parsed.profiles] };
  if (!st.activeId) patch.activeId = parsed.profiles[0].id;
  await chrome.storage.local.set(patch);
  scheduleSubs(st.settings.autoUpdate);
  return { ok: true, count: parsed.profiles.length, errors: parsed.errors };
}

async function updateSubs(onlyUrls) {
  const st = await getState();
  let profiles = st.profiles;
  let activeId = st.activeId;
  let count = 0;
  const errors = [];
  for (const sub of st.subs) {
    if (onlyUrls && !onlyUrls.includes(sub.url)) continue;
    try {
      const { res, text } = await fetchSub(sub.url);
      const parsed = V2Parser.parseInput(text);
      if (!parsed.profiles.length) throw new Error('empty response');
      Object.assign(sub, subMeta(res));
      const old = profiles.filter((p) => p.subId === sub.id);
      const fresh = parsed.profiles.map((p) => {
        const prev = old.find((o) => (o.link && o.link === p.link) || o.name === p.name);
        return { ...p, id: prev?.id || crypto.randomUUID(), subId: sub.id };
      });
      if (old.some((o) => o.id === activeId) && !fresh.some((f) => f.id === activeId)) activeId = fresh[0].id;
      profiles = [...profiles.filter((p) => p.subId !== sub.id), ...fresh];
      sub.updatedAt = Date.now();
      count += fresh.length;
    } catch (e) { errors.push(`${sub.name}: ${e.message}`); }
  }
  await chrome.storage.local.set({ profiles, subs: st.subs, activeId });
  return errors.length && !count ? { ok: false, error: errors.join('\n') } : { ok: true, count, errors };
}

function scheduleSubs(on) {
  chrome.alarms.clear('subs');
  if (on) chrome.alarms.create('subs', { periodInMinutes: 720, delayInMinutes: 5 });
}
chrome.alarms.onAlarm.addListener(async (a) => {
  if (a.name !== 'subs') return;
  const st = await getState();
  if (st.subs.length && st.settings.autoUpdate) updateSubs();
});

// ======================= connectivity test =======================
async function testConnection() {
  const t0 = performance.now();
  try {
    const txt = await fetchText('https://www.cloudflare.com/cdn-cgi/trace', 10000);
    const ms = Math.round(performance.now() - t0);
    const kv = Object.fromEntries(txt.trim().split('\n').map((l) => l.split('=')));
    return { ok: true, ms, ip: kv.ip, loc: kv.loc };
  } catch (e) { return { ok: false, error: e.message }; }
}

// ======================= messages =======================
chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  if (sender.id !== chrome.runtime.id) return false;
  (async () => {
    switch (msg.type) {
      case 'connect': connecting = true; try { return await connect(msg.id); } finally { connecting = false; }
      case 'disconnect': return disconnect();
      case 'test': return testConnection();
      case 'hostPing': return hostCall({ cmd: 'ping' }, 8000);
      case 'log': return hostCall({ cmd: 'log' });
      case 'tcping': return hostCall({ cmd: 'tcping', targets: msg.targets }, 20000);
      case 'addSub': return addSub(msg.url);
      case 'updateSubs': return updateSubs();
      default: return { ok: false, error: 'Unknown message' };
    }
  })().then(sendResponse, (e) => sendResponse({ ok: false, error: e.message }));
  return true;
});

chrome.storage.onChanged.addListener(async (ch, area) => {
  if (area !== 'local' || !ch.profiles || connecting) return;
  const st = await getState();
  if (!st.connected || st.settings.mode !== 'builtin') return;
  const used = new Set([st.activeId, ...st.settings.rules.map((r) => r.serverId).filter(Boolean)]);
  if (st.activeId === 'auto') poolOf(st).forEach((p) => used.add(p.id));
  const before = new Map((ch.profiles.oldValue || []).map((p) => [p.id, JSON.stringify(p.outbound)]));
  const after = ch.profiles.newValue || [];
  const changed = after.some((p) => used.has(p.id) && before.has(p.id) && before.get(p.id) !== JSON.stringify(p.outbound))
    || (st.activeId === 'auto' && poolOf({ ...st, profiles: after }).length !== poolOf({ ...st, profiles: ch.profiles.oldValue || [] }).length);
  if (changed) { connecting = true; try { await connect(); } finally { connecting = false; } }
});

chrome.commands.onCommand.addListener((cmd) => { if (cmd === 'toggle-connection') toggle(); });
chrome.proxy.onProxyError.addListener((d) => console.warn('proxy error', d));

chrome.runtime.onInstalled.addListener(async (d) => {
  if (d.reason === 'install') chrome.tabs.create({ url: 'welcome.html' });
  // migrate older settings (directList / proxyList / bypass) to site rules
  const raw = (await chrome.storage.local.get('settings')).settings;
  if (raw && (raw.directList !== undefined || raw.proxyList !== undefined || raw.bypass !== undefined)) {
    await chrome.storage.local.set({ settings: normalizeSettings(raw) });
  }
  const st = await getState();
  applyBlockRules(st.settings.rules);
  applyAdblock(st.settings.adblock, st.settings.adHide);
  scheduleSubs(st.settings.autoUpdate);
  restore();
});
chrome.runtime.onStartup.addListener(() => restore(true));
getState().then((st) => { applyAdblock(st.settings.adblock, st.settings.adHide); applyBlockRules(st.settings.rules); restore(); });

// If the user revokes site access in chrome://extensions, stop the ad-hiding script.
chrome.permissions.onRemoved.addListener(async () => {
  const st = await getState();
  applyAdblock(st.settings.adblock, st.settings.adHide);
});
