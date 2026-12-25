// V2Link Desktop — DNS, LAN and Tools pages (loaded after app.js; shares its helpers and state)
'use strict';

// =====================================================================
// Local ports
// =====================================================================
// V2Link's own test ports: one always goes through the VPN, one never does (0 = not connected → no proxy)
function probePorts() {
  const b = Number(S().probePort) || 10816;
  return { vpn: rt.connected ? b : 0, direct: rt.connected ? b + 1 : 0 };
}
function lanPorts() {
  const L = state.lan || {};
  return { socks: Number(L.socksPort) || 10820, http: Number(L.httpPort) || 10821, metrics: Number(L.metricsPort) || 10822 };
}
const mono = (t) => `<span class="mono">${esc(t)}</span>`;

// =====================================================================
// DNS
// =====================================================================
// Global servers, then the user's own country, then other countries, then the user's own servers
function dnsGroups() {
  const home = (S().country || rt.info.region || '').toLowerCase();
  const regions = [...new Set(V2Common.dnsList(S()).map(dnsGroup))].filter((g) => g !== 'global' && g !== 'custom');
  regions.sort((a, b) => (b === home) - (a === home) || V2Common.regionName(a).localeCompare(V2Common.regionName(b)));
  return [['global', 'Global'], ...regions.map((g) => [g, V2Common.regionName(g)]), ['custom', 'Your Servers']];
}
const dnsGroup = (x) => x.group === 'intl' ? 'global' : x.group || 'custom';
function dnsOptions(value, { system = false } = {}) {
  let html = system ? '<option value="system">Windows DNS (automatic)</option>' : '';
  for (const [g, label] of dnsGroups()) {
    const items = V2Common.dnsList(S()).filter((x) => dnsGroup(x) === g);
    if (items.length) html += `<optgroup label="${label}">` + items.map((x) => `<option value="${esc(x.id)}">${esc(x.name)}</option>`).join('') + '</optgroup>';
  }
  if (value && value !== 'system' && !V2Common.dnsFind(S(), value)) html += `<option value="${esc(value)}">${esc(value)}</option>`;
  return html;
}

function renderDns(fetchSys) {
  const s = S();
  $('dnsRemote').innerHTML = dnsOptions(s.dnsRemote); $('dnsRemote').value = s.dnsRemote;
  $('dnsDirect').innerHTML = dnsOptions(s.dnsDirect, { system: true }); $('dnsDirect').value = s.dnsDirect;
  const pick = $('sysDnsPick'); const keep = pick.value;
  pick.innerHTML = dnsOptions(''); pick.value = keep || 'cloudflare';
  for (const k of ['dnsViaVpn', 'dnsEncrypted', 'dnsIpv6']) $(k).checked = s[k] !== false && !!s[k];
  if (document.activeElement !== $('dnsHosts')) $('dnsHosts').value = s.dnsHosts || '';
  if (!$('dnsTestDomain').value) $('dnsTestDomain').value = 'google.com';
  renderDnsList();
  if (fetchSys) refreshSysDns();
}

function renderDnsList() {
  const s = S(); const res = rt.dnsRes || {};
  const sysIps = new Set((rt.sysDns || []).flatMap((a) => a.dns || []));
  const icon = { region: ['green', '<path d="M5 21V4"/><path d="M5 4h11l-2 4 2 4H5"/>'], global: ['blue', '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/>'], custom: ['purple', '<path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/>'] };
  let html = '';
  for (const [g, label] of dnsGroups()) {
    const items = V2Common.dnsList(s).filter((x) => dnsGroup(x) === g);
    if (!items.length) continue;
    html += `<div class="row plain sub-head"><span class="row-main"><span class="row-sub"><b>${label}</b></span></span></div>`;
    for (const x of items) {
      const r = res[x.id];
      const badges = (x.id === s.dnsRemote ? '<span class="badge blue">VPN sites</span>' : '') + (x.id === s.dnsDirect ? '<span class="badge blue">Direct sites</span>' : '')
        + (x.v4.some((ip) => sysIps.has(ip)) ? '<span class="badge on">Windows</span>' : '');
      const out = !r ? '' : r.busy ? '<span class="dns-res err">…</span>' : r.error ? `<span class="dns-res err">${esc(r.error)}</span>`
        : r.fake ? '<span class="dns-res fake">Fake answer</span>' : `<span class="dns-res ${r.ms < 80 ? 'good' : r.ms < 250 ? 'mid' : 'bad'}">${r.ms} ms</span>`;
      const [c, path] = icon[g] || icon.region;
      html += `<div class="row dns-row" data-id="${esc(x.id)}">
        <span class="row-icon ${c}"><svg viewBox="0 0 24 24">${path}</svg></span>
        <span class="row-main"><span class="row-title">${esc(x.name)}${badges}</span><span class="row-sub">${esc(x.v4.join(', '))}${x.doh ? ' · DoH' : ''}${x.note ? ' · ' + esc(x.note) : ''}</span></span>
        ${out}<button class="mini" data-more title="More">${ICON.more}</button></div>`;
    }
  }
  $('dnsList').innerHTML = html;
  $$('.dns-row', $('dnsList')).forEach((row) => {
    const open = (e) => { e.preventDefault(); e.stopPropagation(); dnsMenu(row.dataset.id, e.clientX, e.clientY); };
    row.addEventListener('contextmenu', open);
    row.querySelector('[data-more]').onclick = open;
    row.addEventListener('dblclick', () => testDns([row.dataset.id]));
  });
}

function dnsMenu(id, x, y) {
  const d = V2Common.dnsFind(S(), id); if (!d) return;
  const custom = (S().dnsCustom || []).some((c) => c.id === id); // added by the user (by hand or from a country list)
  showMenu(x, y, [
    { head: d.name },
    { label: 'Use for Sites That Use the VPN', icon: 'vpn', action: () => saveSettings({ dnsRemote: id }) || renderDns() },
    { label: 'Use for Sites That Connect Directly', icon: 'direct', action: () => saveSettings({ dnsDirect: id }) || renderDns() },
    { label: 'Set as Windows DNS' + (rt.info.admin ? '' : ' · admin'), icon: 'web', action: () => setSysDns(d) },
    '-',
    { label: 'Test', icon: 'direct', action: () => testDns([id]) },
    { label: 'Copy Addresses', icon: 'copy', action: () => copy(d.v4.join(', ')) },
    ...(custom ? ['-', { label: 'Delete', icon: 'kill', danger: true, action: () => {
      const s = S();
      const patch = { dnsCustom: s.dnsCustom.filter((c) => c.id !== id) };
      if (s.dnsRemote === id) patch.dnsRemote = 'cloudflare';
      if (s.dnsDirect === id) patch.dnsDirect = 'system';
      saveSettings(patch); renderDns();
    } }] : []),
  ]);
}

async function testDns(ids) {
  const list = V2Common.dnsList(S()).filter((x) => !ids || ids.includes(x.id));
  const domain = cleanDomain($('dnsTestDomain').value) || 'google.com';
  rt.dnsRes = rt.dnsRes || {};
  list.forEach((x) => { rt.dnsRes[x.id] = { busy: true }; });
  renderDnsList();
  if (rt.connected && S().mode === 'tun') toast('TUN is on: every DNS question goes through V2Link, so all servers look alike. Disconnect for a real comparison.');
  try {
    const r = await api('dnsTest', { servers: list.map((x) => ({ id: x.id, addr: x.v4[0] })), domain, timeout: 3000 });
    Object.assign(rt.dnsRes, r);
  } catch (e) { toast(e.message, 'err'); list.forEach((x) => { rt.dnsRes[x.id] = { error: 'Failed' }; }); }
  renderDnsList();
}
$('dnsTestAll').onclick = () => testDns(null);
$('dnsPacks').onclick = () => api('openUrl', { url: V2Common.SITE_URL + 'guide.html#dns-lists' }).catch(() => {});
$('dnsTestDomain').addEventListener('keydown', (e) => { if (e.key === 'Enter') testDns(null); });

for (const k of ['dnsRemote', 'dnsDirect']) $(k).addEventListener('change', (e) => { saveSettings({ [k]: e.target.value }); renderDnsList(); });
for (const k of ['dnsViaVpn', 'dnsEncrypted', 'dnsIpv6']) $(k).addEventListener('change', (e) => saveSettings({ [k]: e.target.checked }));
$('dnsHosts').addEventListener('change', (e) => {
  const text = e.target.value;
  const bad = text.split(/\r?\n/).map((l) => l.replace(/#.*$/, '').trim()).filter((l) => l && Object.keys(V2Config.parseHosts(l)).length === 0);
  if (bad.length) toast('Not understood: ' + bad[0] + ' (use: name address)', 'err');
  saveSettings({ dnsHosts: text });
});

function parseDnsLine(line, n) {
  const t = line.replace(/#.*$/, '').split(/[\s,;|]+/).map((x) => x.trim()).filter(Boolean);
  const v4 = t.filter((x) => V2Common.isIp(x) && !x.includes(':'));
  const doh = t.find((x) => /^https:\/\//i.test(x));
  const name = t.filter((x) => !V2Common.isIp(x) && !/^https?:\/\//i.test(x)).join(' ').replace(/[:=]$/, '').trim();
  if (!v4.length && !doh) return null;
  return { id: 'c' + uid(), name: name || `DNS ${n}`, group: 'custom', v4: v4.slice(0, 4), ...(doh ? { doh } : {}) };
}
function addCustomDns(list) {
  const s = S(); const have = new Set(V2Common.dnsList(s).map((x) => x.v4.join(',') + '|' + (x.doh || '')));
  const fresh = list.filter((x) => x && (x.v4.length || x.doh) && !have.has(x.v4.join(',') + '|' + (x.doh || '')));
  fresh.forEach((x) => { if (!x.v4.length) x.v4 = []; });
  if (fresh.length) saveSettings({ dnsCustom: [...s.dnsCustom, ...fresh] });
  return fresh.length;
}
$('dnsAdd').onclick = () => inputSheet('Add DNS Server', [
  { id: 'name', label: 'Name', placeholder: 'My DNS' },
  { id: 'addr', label: 'Addresses', placeholder: '1.2.3.4, 5.6.7.8' },
  { id: 'doh', label: 'DoH (optional)', placeholder: 'https://…/dns-query' },
], 'IPv4 addresses, and a DNS-over-HTTPS address if the server has one.', (v) => {
  const x = parseDnsLine(`${v.name} ${v.addr} ${v.doh}`, S().dnsCustom.length + 1);
  if (!x) { toast('Enter at least one IPv4 address or a https:// DoH address', 'err'); return false; }
  if (v.name.trim()) x.name = v.name.trim();
  if (!addCustomDns([x])) { toast('This server is already in the list', 'err'); return false; }
  renderDns(); toast('DNS added', 'ok');
});
$('dnsExport').onclick = async () => {
  const s = S();
  const data = { v2link_dns: 1, exportedAt: new Date().toISOString(), servers: s.dnsCustom.map(({ id, ...x }) => x),
    settings: { dnsRemote: s.dnsRemote, dnsDirect: s.dnsDirect, dnsViaVpn: s.dnsViaVpn, dnsEncrypted: s.dnsEncrypted, dnsIpv6: s.dnsIpv6, dnsHosts: s.dnsHosts } };
  const f = await api('saveFile', { name: 'v2link-dns.json', data: JSON.stringify(data, null, 2), filter: 'DNS list|*.json' });
  if (f) toast('DNS list saved', 'ok');
};
$('dnsImport').onclick = async () => {
  const f = await api('pickFile', { filter: 'DNS list|*.json;*.txt;*.conf|All files|*.*' });
  if (!f || !f.text) return;
  let list = []; let settings = null;
  try {
    const j = JSON.parse(f.text);
    const arr = Array.isArray(j) ? j : j.servers || [];
    list = arr.map((x, i) => {
      const v4 = (x.v4 || x.ips || x.addresses || x.servers || (x.address ? [x.address] : [])).filter((a) => V2Common.isIp(a) && !String(a).includes(':'));
      const group = /^[a-z]{2}$/i.test(x.group || x.country || '') ? String(x.group || x.country).toLowerCase() : 'custom';
      return (v4.length || x.doh) ? { id: 'c' + uid(), name: x.name || `DNS ${i + 1}`, group, v4, ...(x.doh ? { doh: x.doh } : {}), ...(x.note ? { note: x.note } : {}) } : null;
    });
    if (j.v2link_dns && j.settings) settings = j.settings;
  } catch (e) {
    list = f.text.split(/\r?\n/).map((l, i) => parseDnsLine(l, i + 1));
  }
  const n = addCustomDns(list.filter(Boolean));
  if (settings && await confirmBox('Use the DNS settings from this file too?', 'Which DNS the VPN and direct sites use, and the custom hosts.', { ok: 'Use Them', cancel: 'Only the List' })) {
    const ok = {};
    for (const k of ['dnsRemote', 'dnsDirect', 'dnsViaVpn', 'dnsEncrypted', 'dnsIpv6', 'dnsHosts']) if (k in settings) ok[k] = settings[k];
    // imported ids for custom servers changed: map by address when possible
    for (const k of ['dnsRemote', 'dnsDirect']) if (ok[k] && ok[k] !== 'system' && !V2Common.dnsFind(S(), ok[k])) delete ok[k];
    saveSettings(ok);
  }
  renderDns();
  toast(n ? `${n} DNS server${n > 1 ? 's' : ''} added` : 'No new DNS servers in this file', n ? 'ok' : '');
};

// ---------- Windows DNS ----------
async function refreshSysDns() {
  try { rt.sysDns = await api('sysDns'); } catch (e) { rt.sysDns = []; }
  const a = rt.sysDns || [];
  $('sysDnsNow').textContent = a.length ? a.map((x) => `${x.name}: ${(x.dns || []).filter((d) => !d.includes(':')).join(', ') || '—'}${x.manual ? '' : ' (automatic)'}`).join(' · ') : 'No connected network';
  $('sysDnsReset').disabled = !a.some((x) => x.manual);
  renderDnsList();
}
async function setSysDns(d) {
  if (!rt.info.admin) {
    if (await confirmBox('Administrator rights needed', 'Changing Windows DNS needs administrator rights. Restart V2Link as administrator now?', { ok: 'Restart as Admin' })) elevate(rt.connected);
    return;
  }
  try { await api('sysDnsSet', { servers: d.v4 }); toast(`Windows now uses ${d.name}`, 'ok'); }
  catch (e) { toast(e.message, 'err'); }
  refreshSysDns();
}
$('sysDnsApply').onclick = () => { const d = V2Common.dnsFind(S(), $('sysDnsPick').value); if (d) setSysDns(d); };
$('sysDnsReset').onclick = async () => {
  if (!rt.info.admin) { setSysDns({ v4: [] }); return; }
  try { await api('sysDnsReset'); toast('Windows DNS is automatic again', 'ok'); } catch (e) { toast(e.message, 'err'); }
  refreshSysDns();
};

// =====================================================================
// Tools: speed test
// =====================================================================
rt.speed = { running: false, via: 'vpn', res: {} };
function renderTools() {
  const sp = rt.speed;
  seg($('speedVia'), sp.via);
  $('speedStart').textContent = sp.running ? 'Stop' : 'Start';
  $('speedStart').className = 'btn large ' + (sp.running ? 'gray' : 'filled');
  const r = sp.res;
  $('spPing').textContent = r.ping ? `${r.ping.ms} ms` : '—';
  $('spPing').title = r.ping ? `average ${r.ping.avg} ms · jitter ${r.ping.jitter} ms · first ${r.ping.first} ms` : '';
  $('spDown').textContent = r.down ? `${r.down.mbps} Mbps` : '—';
  $('spUp').textContent = r.up ? `${r.up.mbps} Mbps` : '—';
  const hist = state.speedHist || [];
  $('speedHist').classList.toggle('hidden', !hist.length);
  $('speedHist').innerHTML = hist.map((h) => `<div class="row"><span class="row-main"><span class="row-title">${h.via === 'vpn' ? esc(h.server || 'VPN') : 'Without VPN'}</span><span class="row-sub">${new Date(h.at).toLocaleString()}</span></span>
    <span class="row-value">↓ ${h.down ?? '—'} · ↑ ${h.up ?? '—'} Mbps · ${h.ping ?? '—'} ms</span></div>`).join('');
}
onSeg($('speedVia'), (v) => { if (!rt.speed.running) rt.speed.via = v; renderTools(); });
function onSpeed(d) {
  if (!rt.speed.running || !d) return;
  const phases = ['ping', 'down', 'up'];
  const i = phases.indexOf(d.kind);
  $('speedBar').style.width = Math.round(((i + (d.p || 0)) / 3) * 100) + '%';
  if (d.kind === 'ping') { $('speedNow').textContent = d.ms ?? '…'; $('speedUnit').textContent = 'ms'; }
  else { $('speedNow').textContent = d.mbps != null ? (d.mbps >= 100 ? Math.round(d.mbps) : d.mbps.toFixed(1)) : '…'; $('speedUnit').textContent = 'Mbps'; }
}
$('speedStart').onclick = async () => {
  const sp = rt.speed;
  if (sp.running) { sp.running = false; api('speedStop').catch(() => {}); renderTools(); return; }
  if (sp.via === 'vpn' && !rt.connected) { toast('Connect first to test through the VPN'); return; }
  const port = sp.via === 'vpn' ? probePorts().vpn : probePorts().direct;
  sp.running = true; sp.res = {}; renderTools();
  const label = { ping: 'Ping…', down: 'Download…', up: 'Upload…' };
  try {
    for (const kind of ['ping', 'down', 'up']) {
      if (!sp.running) break;
      $('speedPhase').textContent = label[kind];
      sp.res[kind] = await api('speed', { kind, port, seconds: kind === 'ping' ? 5 : 10 });
      renderTools();
    }
    if (sp.running) {
      $('speedPhase').textContent = sp.via === 'vpn' ? `Through ${activeProfile()?.name || 'the VPN'}` : 'Without the VPN';
      $('speedNow').textContent = sp.res.down ? sp.res.down.mbps : '—'; $('speedUnit').textContent = 'Mbps download';
      state.speedHist = [{ at: Date.now(), via: sp.via, server: sp.via === 'vpn' ? activeProfile()?.name : '', ping: sp.res.ping?.ms, down: sp.res.down?.mbps, up: sp.res.up?.mbps }, ...(state.speedHist || [])].slice(0, 8);
      save();
    }
  } catch (e) {
    if (sp.running) { $('speedPhase').textContent = e.message; toast(e.message, 'err'); }
  }
  $('speedBar').style.width = '0';
  sp.running = false; renderTools();
};

// =====================================================================
// Tools: site test
// =====================================================================
// Which way V2Link would send a site, following the same order as the Xray config
function routeFor(host) {
  const s = S(); const rules = (s.rules || []).filter((r) => r.enabled !== false);
  const ip = V2Common.isIp(host);
  if (ip && state.firewall.ips.some((x) => x.enabled !== false && V2Common.ipInRule(host, x.value))) return { action: 'block', why: 'Blocked on the Firewall page' };
  if (ip && /^(10\.|127\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(host)) return { action: 'direct', why: 'Local network address' };
  let best = null;
  for (const r of rules) if (r.type === 'domain' && V2Common.domainMatches(host, r.value) && (!best || r.value.length > best.value.length)) best = r;
  if (!best && ip) best = rules.find((r) => r.type === 'ip' && V2Common.ipInRule(host, r.value)) || null;
  if (best) {
    const srv = best.serverId && state.profiles.find((p) => p.id === best.serverId);
    return { action: best.action, why: `Your rule for ${best.value}` + (srv ? ` (server ${srv.name})` : '') };
  }
  const lists = rules.filter((r) => r.type === 'geosite').map((r) => r.value);
  const note = lists.length ? ` Your site lists (${lists.slice(0, 3).join(', ')}) are checked by Xray and may change this.` : '';
  if (s.routing === 'bypass-country' && /^[a-z]{2}$/.test(s.country || '')) {
    if (V2Common.countryTlds(s.country).some((t) => host.endsWith('.' + t))) return { action: 'direct', why: `.${s.country} sites connect directly` };
    return { action: 'proxy', why: `Uses the VPN, unless the site's address is in ${regionName(s.country)}. Then it connects directly.` + note };
  }
  if (s.routing === 'selected') return { action: 'direct', why: 'Only sites in your VPN list use the VPN.' + note };
  return { action: 'proxy', why: 'Everything uses the VPN unless a rule says otherwise.' + note };
}

const okStatus = (r) => r && r.ok && r.status < 500 && r.status !== 403 && r.status !== 451;
function probeText(r) {
  if (!r) return '—';
  if (r.skipped) return r.skipped;
  if (r.error) return `${r.error} · ${r.ms} ms`;
  const what = r.status >= 300 && r.status < 400 ? 'Redirect' : r.status === 403 ? 'Forbidden (403)' : r.status === 451 ? 'Blocked for legal reasons (451)' : r.status < 400 ? 'OK' : 'Error';
  return `${what} ${r.status} · ${r.ms} ms`;
}

async function siteTest() {
  let raw = $('siteInput').value.trim();
  if (!raw) return;
  if (!/^https?:\/\//i.test(raw)) raw = 'https://' + raw;
  let url;
  try { url = new URL(raw); } catch (e) { toast('Not a valid address', 'err'); return; }
  const host = url.hostname.toLowerCase();
  rt.siteHost = cleanDomain(host) || host;
  $('siteGo').disabled = true; $('siteGo').textContent = 'Testing…';
  $('siteResult').classList.remove('hidden');
  $('siteVerdict').textContent = 'Testing…';
  $('siteRows').innerHTML = '';
  const route = routeFor(host);
  const P = probePorts();
  const isIp = V2Common.isIp(host);
  const [direct, vpn, dns] = await Promise.all([
    api('probe', { url: url.href, port: P.direct, timeout: 8000 }).catch((e) => ({ error: e.message, ms: 0 })),
    rt.connected ? api('probe', { url: url.href, port: P.vpn, timeout: 12000 }).catch((e) => ({ error: e.message, ms: 0 })) : Promise.resolve({ skipped: 'Connect to test through the VPN' }),
    isIp ? Promise.resolve({}) : api('dnsTest', { servers: [{ id: 'sys', addr: 'system' }, ...(rt.connected ? [{ id: 'vpn', addr: 'https://1.1.1.1/dns-query', viaVpn: true }] : [])], domain: host, timeout: 5000, proxyPort: P.vpn }).catch(() => ({})),
  ]);
  const fake = dns.sys && dns.sys.fake;
  const dnsLine = (r) => !r ? '—' : r.error ? r.error : (r.fake ? 'Fake: ' : '') + (r.ips || []).filter((x) => !x.includes(':')).slice(0, 3).join(', ') + (r.ms != null ? ` · ${r.ms} ms` : '');
  const tunNote = rt.connected && S().mode === 'tun' ? ' (TUN on: answered by V2Link)' : '';
  const rows = [
    ['V2Link Sends It', `<b>${{ proxy: 'Through the VPN', direct: 'Directly', block: 'Blocked' }[route.action]}</b>`, route.why],
    ['Without the VPN', esc(probeText(direct)), ''],
    ['Through the VPN', esc(probeText(vpn)), ''],
    ...(isIp ? [] : [['DNS on This PC' + tunNote, esc(dnsLine(dns.sys)), fake ? 'Your internet provider answered with a filter address.' : '']]),
    ...(dns.vpn ? [['DNS Through the VPN', esc(dnsLine(dns.vpn)), '']] : []),
  ];
  $('siteRows').innerHTML = rows.map(([k, v, sub]) => `<div class="row kv-row"><span class="row-main"><span class="row-title">${k}</span>${sub ? `<span class="row-sub">${esc(sub)}</span>` : ''}</span><span class="row-value">${v}</span></div>`).join('');

  const dOk = okStatus(direct), vOk = okStatus(vpn);
  let verdict;
  if (direct.status === 403 || direct.status === 451) verdict = vOk ? 'This site blocks users from your country. Use the VPN for it.' + ((S().country || rt.info.region) === 'ir' ? ' An anti-sanction DNS such as Shecan (DNS page) can also work.' : '') : 'This site refuses your connection, with and without the VPN.';
  else if (dOk && vOk) verdict = route.action === 'proxy' ? 'Works without the VPN too. Add it to Direct to save VPN traffic and get your full local speed.' : 'Works both ways.';
  else if (dOk && !vOk && rt.connected) verdict = 'Works directly but not through your server. Add it to Direct.';
  else if (dOk) verdict = 'Works without the VPN.';
  else if (!dOk && vOk) verdict = (fake || /reset|filtered|intercepted/i.test(direct.error || '') ? 'Filtered on your network' : 'Not reachable without the VPN') + '. It needs the VPN.' + (route.action !== 'proxy' ? ' V2Link currently does NOT send it through the VPN: choose “Always Use the VPN”.' : '');
  else if (!rt.connected) verdict = fake || /reset|filtered/i.test(direct.error || '') ? 'Filtered on your network. Connect and it will go through the VPN.' : 'Not reachable without the VPN. Connect to test through the VPN.';
  else verdict = 'Not reachable either way. The site may be down, or your server can’t reach it.';
  $('siteVerdict').textContent = verdict;
  $('siteGo').disabled = false; $('siteGo').textContent = 'Test';
}
$('siteGo').onclick = siteTest;
$('siteInput').addEventListener('keydown', (e) => { if (e.key === 'Enter') siteTest(); });
$$('[data-site-act]').forEach((b) => { b.onclick = () => { if (rt.siteHost) addDomains(b.dataset.siteAct, rt.siteHost); }; });

// =====================================================================
// LAN
// =====================================================================
function normalizeLan(raw) {
  const L = { on: false, joined: [], ...(raw || {}) };
  L.host = { enabled: false, name: '', port: 0, net: 0, privateKey: '', publicKey: '', shortId: '', sni: 'www.speedtest.net', members: [], shareInternet: false, shareLan: false, addr: '', ...(L.host || {}) };
  L.host.members = Array.isArray(L.host.members) ? L.host.members : [];
  L.joined = Array.isArray(L.joined) ? L.joined : [];
  return L;
}
rt.lanSeen = {}; rt.lanJoinedOk = {};
const lanTimers = {};
function lanApply() { clearTimeout(lanTimers.apply); lanTimers.apply = setTimeout(lanApplyNow, 350); }
async function lanApplyNow() {
  const L = state.lan;
  const want = L.on && ((L.host.enabled && L.host.privateKey && L.host.members.length) || L.joined.some((j) => j.enabled !== false) || (L.host.enabled && L.host.privateKey));
  const was = !!rt.lanRunning;
  if (!want) {
    if (rt.lanRunning) await api('lanStop').catch(() => {});
    rt.lanRunning = false; rt.lanTun = false; rt.lanError = null;
  } else {
    const P = lanPorts(); const s = S(); const pp = Number(s.probePort) || 10816;
    const cfg = V2Lan.buildConfig({ host: L.host.enabled ? { ...L.host, metricsPort: P.metrics } : null, joined: L.joined, socksPort: P.socks, httpPort: P.http, metricsPort: P.metrics },
      { tun: !!rt.info.admin, privatePorts: [s.socksPort, s.httpPort, s.metricsPort, pp, pp + 1, P.socks, P.http] });
    try {
      const r = await api('lanStart', { config: JSON.stringify(cfg, null, 1), metricsPort: P.metrics, tun: !!rt.info.admin });
      rt.lanRunning = !!r.running; rt.lanTun = !!r.tun; rt.lanError = null;
      if (L.host.enabled && rt.info.admin) api('lanFirewall', { port: L.host.port, on: true }).catch(() => {});
    } catch (e) { rt.lanRunning = false; rt.lanTun = false; rt.lanError = e.message; }
  }
  if (was !== rt.lanRunning && rt.connected) reconnectSoon(); // the VPN config routes 10.77.x.x to the LAN
  renderLan();
}
function onLanExit(d) {
  rt.lanRunning = false; rt.lanTun = false; rt.lanError = (d && d.error) || 'stopped';
  renderLan();
  toast('V2Link LAN stopped: ' + rt.lanError, 'err');
  if (state.lan.on) { clearTimeout(lanTimers.retry); lanTimers.retry = setTimeout(() => { if (state.lan.on && !rt.lanRunning) lanApplyNow(); }, 8000); }
}

function lanMemberOnline(m) { const t = rt.lanSeen['n' + m.n]; return t && Date.now() - t < 90e3; }
function renderLan(fetch) {
  const L = state.lan; const H = L.host; const P = lanPorts();
  $('lanOn').checked = !!L.on;
  $('lanState').textContent = !L.on ? 'Off' : rt.lanError ? 'Error: ' + rt.lanError.split('\n')[0] : rt.lanRunning
    ? 'On' + (rt.lanTun ? ' · every app can reach the network' : ' · without the LAN adapter') : (H.enabled || L.joined.length ? 'Starting…' : 'On · join or host a network');
  $('navLan').textContent = L.on && rt.lanRunning ? 'ON' : '';
  // banner
  let b = '';
  if (L.on && !rt.info.admin) b = `<div class="banner"><div class="banner-text"><b>Run as administrator for the LAN adapter</b><span>Without it, only apps set to SOCKS 127.0.0.1:${P.socks} — or the VPN in TUN mode — can reach friends' addresses.</span></div><button class="btn filled elevateBtn2">Restart as Admin</button></div>`;
  if (rt.lanError && L.on) b += `<div class="alert">${esc(rt.lanError)}</div>`;
  $('lanBanner').innerHTML = b;
  $$('.elevateBtn2', $('lanBanner')).forEach((x) => { x.onclick = () => elevate(rt.connected); });

  // joined networks
  $('lanJoined').innerHTML = L.joined.length ? L.joined.map((j) => {
    const st = rt.lanJoinedOk[j.id];
    const dot = j.enabled === false || !L.on ? '' : !rt.lanRunning ? 'wait' : st == null ? 'wait' : st.ok ? 'on' : 'off';
    const status = j.enabled === false ? 'Paused' : !L.on ? 'LAN is off' : !rt.lanRunning ? 'Not running' : st == null ? 'Checking…' : st.ok ? `Online · ${st.ms} ms` : 'Host not reachable';
    return `<div class="row lan-row" data-jid="${esc(j.id)}"><span class="sdot ${dot}"></span>
      <span class="row-main"><span class="row-title">${esc(j.name || 'Network')}</span><span class="row-sub">You ${mono(V2Lan.ipOf(j.net, j.me))} · Host ${mono(V2Lan.ipOf(j.net, 1))} · ${esc(status)}</span></span>
      <button class="mini" data-more title="More">${ICON.more}</button></div>`;
  }).join('') : '<div class="row plain"><span class="row-sub">Got an invite (v2lan://…) from a friend? Join their network.</span></div>';
  $$('.lan-row', $('lanJoined')).forEach((row) => {
    const open = (e) => { e.preventDefault(); e.stopPropagation(); joinedMenu(row.dataset.jid, e.clientX, e.clientY); };
    row.addEventListener('contextmenu', open); row.querySelector('[data-more]').onclick = open;
  });

  // hosting
  $('lanHostOn').checked = !!H.enabled;
  $$('[data-dep="lanHostOn"]').forEach((el) => el.classList.toggle('hidden', !H.enabled));
  if (document.activeElement !== $('lanHostName')) $('lanHostName').value = H.name || '';
  if (document.activeElement !== $('lanHostPort')) $('lanHostPort').value = H.port || '';
  if (document.activeElement !== $('lanHostAddr')) $('lanHostAddr').value = H.addr || '';
  $('lanShareNet').checked = !!H.shareInternet; $('lanShareLan').checked = !!H.shareLan;
  $('lanAddrSub').textContent = H.addr ? 'Set by you (a domain or IP)' : rt.lanPublic ? `Found: ${rt.lanPublic}${rt.connected && S().mode === 'tun' ? ' . Whole PC mode is on, so this may be the VPN\'s address' : ''}` : 'Your internet address, found automatically';
  $('lanUpnpSub').textContent = rt.lanUpnp || 'Asks your router to forward the port (UPnP)';
  $('lanMembersHead').classList.toggle('hidden', !H.enabled);
  $('lanMembers').classList.toggle('hidden', !H.enabled);
  const you = H.net ? `<div class="row"><span class="sdot ${rt.lanRunning ? 'on' : ''}"></span><span class="row-main"><span class="row-title">This PC (host)</span><span class="row-sub">${mono(V2Lan.ipOf(H.net, 1))} · network 10.77.${H.net}.0/24</span></span></div>` : '';
  $('lanMembers').innerHTML = you + (H.members.length ? H.members.map((m) => {
    const on = lanMemberOnline(m);
    return `<div class="row lan-row" data-mid="${esc(m.id)}"><span class="sdot ${on ? 'on' : ''}"></span>
      <span class="row-main"><span class="row-title">${esc(m.name || 'Friend')}</span><span class="row-sub">${mono(V2Lan.ipOf(H.net, m.n))} · ${on ? 'Online' : 'Offline'}${rt.lanBytes && rt.lanBytes['n' + m.n] ? ' · ' + bytes(rt.lanBytes['n' + m.n]) : ''}</span></span>
      <button class="mini" data-more title="More">${ICON.more}</button></div>`;
  }).join('') : '<div class="row plain"><span class="row-sub">No friends yet. Invite someone.</span></div>');
  $$('.lan-row', $('lanMembers')).forEach((row) => {
    const open = (e) => { e.preventDefault(); e.stopPropagation(); memberMenu(row.dataset.mid, e.clientX, e.clientY); };
    row.addEventListener('contextmenu', open); row.querySelector('[data-more]').onclick = open;
  });

  // this PC
  $('lanTunSub').textContent = rt.lanTun ? 'On. Every app can reach 10.77.x.x addresses' : rt.info.admin ? 'Starts with the LAN' : 'Needs administrator rights';
  $('lanElevate').classList.toggle('hidden', !!rt.info.admin);
  $('lanPortsSub').textContent = `SOCKS5 127.0.0.1:${P.socks} · HTTP 127.0.0.1:${P.http}`;
  if (fetch) { lanPoll(true); if (H.enabled && !rt.lanPublic) findPublicIp(); }
}

async function findPublicIp() {
  try { rt.lanPublic = await api('publicIp'); } catch (e) { rt.lanPublic = null; }
  renderLan();
}
const lanAddr = () => state.lan.host.addr || rt.lanPublic;

async function lanPoll(force) {
  if (!rt.lanRunning) return;
  const L = state.lan;
  if (L.host.enabled) {
    const st = await api('lanStats').catch(() => null);
    const u = (st && st.user) || {};
    rt.lanPrev = rt.lanPrev || {}; rt.lanBytes = rt.lanBytes || {};
    for (const m of L.host.members) {
      const t = ['m' + m.n, 'r' + m.n].reduce((a, k) => a + ((u[k] && (u[k].uplink || 0) + (u[k].downlink || 0)) || 0), 0);
      if (rt.lanPrev['n' + m.n] != null && t !== rt.lanPrev['n' + m.n]) rt.lanSeen['n' + m.n] = Date.now();
      if (rt.lanPrev['n' + m.n] == null && t > 0) rt.lanSeen['n' + m.n] = Date.now();
      rt.lanPrev['n' + m.n] = t; rt.lanBytes['n' + m.n] = t;
    }
  }
  const now = Date.now();
  if (force || !lanTimers.lastProbe || now - lanTimers.lastProbe > 10000) {
    lanTimers.lastProbe = now;
    await Promise.all(L.joined.filter((j) => j.enabled !== false && j.metricsPort).map(async (j) => {
      const r = await api('probe', { url: `http://${V2Lan.ipOf(j.net, 1)}:${j.metricsPort}/debug/vars`, port: lanPorts().http, timeout: 6000 }).catch(() => null);
      rt.lanJoinedOk[j.id] = { ok: !!(r && r.ok && r.status === 200), ms: r && r.ms };
    }));
  }
  if (rt.page === 'lan') renderLan();
}
setInterval(() => { if (rt.lanRunning && (rt.page === 'lan' || state.lan.host.enabled)) lanPoll(false); }, 3000);

// ---- switches ----
$('lanOn').addEventListener('change', (e) => { state.lan.on = e.target.checked; save(); lanApply(); renderLan(); });
$('lanHostOn').addEventListener('change', async (e) => {
  const H = state.lan.host;
  if (e.target.checked && !H.privateKey) {
    try {
      const k = await api('x25519');
      Object.assign(H, k, { shortId: V2Lan.randomHex(4), net: H.net || V2Lan.randomNet(), port: H.port || V2Lan.randomPort(), name: H.name || 'My LAN' });
      while (state.lan.joined.some((j) => j.net === H.net)) H.net = V2Lan.randomNet();
    } catch (err) { toast(err.message, 'err'); e.target.checked = false; return; }
  }
  H.enabled = e.target.checked;
  if (H.enabled) state.lan.on = true;
  save(); lanApply(); renderLan(true);
  if (H.enabled) { findPublicIp(); openPort(true); }
});
$('lanHostName').addEventListener('change', (e) => { state.lan.host.name = e.target.value.trim(); save(); renderLan(); });
$('lanHostAddr').addEventListener('change', (e) => { state.lan.host.addr = e.target.value.trim().replace(/^[a-z]+:\/\//i, '').replace(/[/:].*$/, ''); save(); renderLan(); });
$('lanHostPort').addEventListener('change', (e) => {
  const v = parseInt(e.target.value, 10);
  if (!(v >= 1 && v <= 65535)) { toast('Invalid port', 'err'); renderLan(); return; }
  if (state.lan.host.members.length) toast('The port changed. Send your friends new invites', 'err');
  state.lan.host.port = v; save(); lanApply(); renderLan();
});
$('lanShareNet').addEventListener('change', (e) => { state.lan.host.shareInternet = e.target.checked; save(); lanApply(); });
$('lanShareLan').addEventListener('change', (e) => { state.lan.host.shareLan = e.target.checked; save(); lanApply(); });
async function openPort(silent) {
  const H = state.lan.host;
  if (!H.port) return;
  rt.lanUpnp = 'Asking the router…'; renderLan();
  try {
    const r = await api('upnp', { port: H.port, on: true });
    const ext = r.external || '';
    rt.lanUpnp = `Port ${H.port} forwarded to ${r.local}` + (ext ? ` · router address ${ext}` : '');
    if (ext && /^(10\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.|172\.(1[6-9]|2\d|3[01])\.|192\.168\.)/.test(ext)) rt.lanUpnp = `Your router has a private address (${ext}): your provider uses CGNAT, so friends can't reach this PC. Let a friend host instead.`;
    if (!silent) toast('Port opened in the router', 'ok');
  } catch (e) {
    rt.lanUpnp = e.message;
    if (!silent) toast(e.message, 'err');
  }
  renderLan();
}
$('lanUpnp').onclick = () => openPort(false);
$('lanRefresh').onclick = () => { lanPoll(true); if (state.lan.host.enabled) findPublicIp(); };

// ---- invites ----
function showInvite(m) {
  const H = state.lan.host; const addr = lanAddr();
  if (!addr) { toast('V2Link could not find your internet address. Type it in “Address Friends Use”.', 'err'); return; }
  const host = { ...H, metricsPort: lanPorts().metrics };
  $('invTitle').textContent = `Invite ${m.name || 'Friend'}`;
  $('invText').value = V2Lan.makeInvite(host, m, addr);
  $('invHint').textContent = `Send this to ${m.name || 'your friend'} only, it is their personal key. In V2Link: LAN Party, Host on your own port, Join with an invite. Their address will be ${V2Lan.ipOf(H.net, m.n)}; yours is ${V2Lan.ipOf(H.net, 1)}.`;
  $('invVpnGroup').classList.toggle('hidden', !H.shareInternet);
  $('invCopy').onclick = async () => { await api('copy', { text: $('invText').value }); toast('Invite copied', 'ok'); };
  $('invVpn').onclick = async () => { await api('copy', { text: V2Lan.vpnLink(H, m, addr) }); toast('VPN link copied', 'ok'); };
  $('invVpnQr').onclick = () => showQr(`${H.name || 'V2Link LAN'} · ${m.name || 'Friend'}`, V2Lan.vpnLink(H, m, addr), 'Personal to this friend. Scan with a V2Ray / Xray app to use your internet.');
  openSheet('inviteSheet');
}
$('lanInvite').onclick = () => inputSheet('Invite a Friend', [{ id: 'name', label: 'Friend’s Name', placeholder: 'Ali' }], 'Each friend gets a personal invite and address. You can remove a friend at any time.', (v) => {
  const H = state.lan.host;
  const used = new Set(H.members.map((m) => m.n));
  let n = 2; while (used.has(n) && n < 254) n++;
  if (n >= 254) { toast('This network is full', 'err'); return false; }
  const m = { id: uid(), name: v.name.trim() || `Friend ${n - 1}`, uuid: V2Lan.uuid(), ruuid: V2Lan.uuid(), n, enabled: true, createdAt: Date.now() };
  H.members.push(m); state.lan.on = true;
  save(); lanApply(); renderLan();
  setTimeout(() => showInvite(m), 120);
});
function memberMenu(id, x, y) {
  const H = state.lan.host; const m = H.members.find((z) => z.id === id); if (!m) return;
  showMenu(x, y, [
    { head: m.name },
    { label: 'Show Invite', icon: 'copy', action: () => showInvite(m) },
    { label: `Copy Address (${V2Lan.ipOf(H.net, m.n)})`, icon: 'copy', action: () => copy(V2Lan.ipOf(H.net, m.n)) },
    '-',
    { label: 'Remove from Network', icon: 'kill', danger: true, action: async () => {
      if (!(await confirmBox(`Remove ${m.name}?`, 'Their invite stops working. You can invite them again later.', { ok: 'Remove', danger: true }))) return;
      H.members = H.members.filter((z) => z.id !== id); save(); lanApply(); renderLan();
    } },
  ]);
}

// ---- joining ----
$('lanJoin').onclick = () => inputSheet('Join a Network', [{ id: 'inv', label: 'Invite', placeholder: 'v2lan://…' }], 'Paste the invite your friend sent you.', (v) => joinInvite(v.inv));
function joinInvite(text) {
  let inv;
  try { inv = V2Lan.parseInvite(text); } catch (e) { toast(e.message, 'err'); return false; }
  const L = state.lan;
  if (L.joined.some((j) => j.uuid === inv.uuid)) { toast('You already joined with this invite', 'err'); return false; }
  if (L.host.enabled && L.host.net === inv.net) { toast('This network uses the same addresses as the one you host. Ask your friend for a new invite.', 'err'); return false; }
  L.joined = L.joined.filter((j) => !(j.addr === inv.addr && j.port === inv.port && j.net === inv.net)); // a new invite for the same network replaces the old one
  const j = { id: uid(), ...inv, enabled: true, exposeMe: true };
  L.joined.push(j); L.on = true;
  save(); lanApply(); renderLan();
  toast(`Joined ${inv.name}. Your address is ${V2Lan.ipOf(inv.net, inv.me)}`, 'ok');
  setTimeout(() => lanPoll(true), 4000);
  return true;
}
function joinedMenu(id, x, y) {
  const L = state.lan; const j = L.joined.find((z) => z.id === id); if (!j) return;
  showMenu(x, y, [
    { head: j.name },
    { label: `Copy Host Address (${V2Lan.ipOf(j.net, 1)})`, icon: 'copy', action: () => copy(V2Lan.ipOf(j.net, 1)) },
    { label: `Copy My Address (${V2Lan.ipOf(j.net, j.me)})`, icon: 'copy', action: () => copy(V2Lan.ipOf(j.net, j.me)) },
    { label: 'Check Now', icon: 'direct', action: () => lanPoll(true) },
    ...(j.inet ? [{ label: 'Use Host’s Internet as VPN Server', icon: 'vpn', action: () => addLanServer(j) }] : []),
    '-',
    { label: j.exposeMe === false ? 'Let the Network Reach This PC' : 'Don’t Let the Network Reach This PC', icon: j.exposeMe === false ? 'unlock' : 'lock', action: () => { j.exposeMe = j.exposeMe === false; save(); lanApply(); toast(j.exposeMe ? 'Friends can reach this PC' : 'Friends can no longer reach this PC (you can still reach them)'); } },
    { label: j.enabled === false ? 'Resume' : 'Pause', icon: 'more', action: () => { j.enabled = j.enabled === false; save(); lanApply(); renderLan(); } },
    { label: 'Leave Network', icon: 'kill', danger: true, action: async () => {
      if (!(await confirmBox(`Leave ${j.name}?`, 'You need a new invite to join again.', { ok: 'Leave', danger: true }))) return;
      L.joined = L.joined.filter((z) => z.id !== id); save(); lanApply(); renderLan();
    } },
  ]);
}
function addLanServer(j) {
  const r = V2Parser.parseInput(V2Lan.inviteVpnLink(j));
  if (!r.profiles.length) { toast('Could not add the server', 'err'); return; }
  const p = { id: uid(), ...r.profiles[0] };
  if (state.profiles.some((x) => x.address === p.address && x.port === p.port && x.outbound?.settings?.vnext?.[0]?.users?.[0]?.id === j.uuid)) { toast('This server is already in your list'); return; }
  state.profiles.push(p); save(); render(); updateTray();
  toast(`Added “${p.name}” to Servers`, 'ok');
}

// =====================================================================
// Start-up
// =====================================================================
// =====================================================================
// QR codes
// =====================================================================
function showQr(title, text, hint) {
  try { $('qrBox').innerHTML = V2QR.svg(text, { ecl: text.length > 600 ? 'L' : 'M' }); }
  catch (e) { toast(e.message, 'err'); return; }
  $('qrTitle').textContent = title || 'QR Code';
  $('qrHint').textContent = hint || '';
  $('qrCopy').onclick = async () => { await api('copy', { text }); toast('Copied', 'ok'); };
  openSheet('qrSheet');
}
$('edQr').onclick = () => { const p = state.profiles.find((x) => x.id === rt.editing); if (p) showQr(p.name, V2Parser.toLink(p), 'Scan with V2Link or any V2Ray / Xray app on your phone.'); };

// =====================================================================
// Links opened with V2Link (vless://, ss://, v2lan://, v2link://import?url=…)
// =====================================================================
function openLink(text) {
  text = String(text || '').trim();
  if (!text) return;
  if (/^v2net:\/\//i.test(text)) {
    go('lan');
    confirmBox('Join this network?', 'Everyone in it can reach the games and servers on this PC. Only join networks of people you trust.', { ok: 'Join' }).then((ok) => ok && meshInviteOpen(text));
    return;
  }
  if (/^v2lan:\/\//i.test(text)) {
    let inv; try { inv = V2Lan.parseInvite(text); } catch (e) { toast(e.message, 'err'); return; }
    go('lan');
    confirmBox(`Join “${inv.name}”?`, `Your address in this network will be ${V2Lan.ipOf(inv.net, inv.me)}. Only join networks of people you trust.`, { ok: 'Join' }).then((ok) => ok && joinInvite(text));
    return;
  }
  const m = text.match(/^v2link:\/\/(?:import|add)\/?\?(?:url|link)=(.+)$/i);
  if (m) { try { text = decodeURIComponent(m[1]); } catch (e) { /* keep */ } }
  // never import silently: show it in Add Servers, the user presses Add
  go('servers'); openAdd();
  $('input').value = text;
  $('importMsg').textContent = 'Opened from a link. Check it, then press Add.';
}

// =====================================================================
// Browser extension, link handler, shortcut
// =====================================================================
async function applyIntegrations() {
  const s = S();
  api('hotkey', { on: s.hotkey !== false }).then((ok) => { if (s.hotkey !== false && ok === false) toast('Ctrl+Alt+V is used by another app', 'err'); }).catch(() => {});
  try { rt.info.browserHost = await api('browserHost', { on: s.browserHost !== false }); } catch (e) { console.warn(e); }
  renderIntegrations();
}
function renderIntegrations() {
  $('browserHost').checked = S().browserHost !== false;
  $('browserHostSub').textContent = S().browserHost !== false
    ? (rt.info.browserHost ? 'On. The V2Link extension in Chrome, Edge or Brave uses this app' : 'Could not register with the browsers')
    : 'The V2Link browser extension uses this app, no separate helper needed';
  $('linkHandler').checked = !!rt.info.linkHandler;
}
$('hotkey').addEventListener('change', () => api('hotkey', { on: $('hotkey').checked }).catch(() => {}));
$('browserHost').addEventListener('change', async () => {
  saveSettings({ browserHost: $('browserHost').checked });
  try { rt.info.browserHost = await api('browserHost', { on: $('browserHost').checked }); } catch (e) { toast(e.message, 'err'); }
  renderIntegrations();
});
$('linkHandler').addEventListener('change', async () => {
  try { rt.info.linkHandler = await api('linkHandler', { on: $('linkHandler').checked }); toast($('linkHandler').checked ? 'Server links now open in V2Link' : 'Server links no longer open in V2Link', 'ok'); }
  catch (e) { toast(e.message, 'err'); }
  renderIntegrations();
});

// =====================================================================
// App updates (GitHub releases, checked with SHA-256)
// =====================================================================
const updProxy = () => (rt.connected && S().mode !== 'tun' ? S().httpPort : 0);
async function checkUpdate(manual) {
  if (manual) { $('updBtn').disabled = true; $('updSub').textContent = 'Checking…'; }
  try {
    const r = await api('checkUpdate', { proxyPort: updProxy() });
    state.updateCheckedAt = Date.now(); save();
    rt.update = r.newer ? r : null;
    if (manual && !r.newer) toast('V2Link is up to date', 'ok');
  } catch (e) {
    if (manual) toast('Could not check for updates: ' + e.message, 'err');
  }
  if (manual) $('updBtn').disabled = false;
  renderUpdate(); renderBanners();
}
function renderUpdate() {
  const u = rt.update;
  $('updSub').textContent = u ? `Version ${u.version} is available` : state.updateCheckedAt ? `Up to date · checked ${new Date(state.updateCheckedAt).toLocaleDateString()}` : `Version ${rt.info.version}`;
  $('updBtn').textContent = u ? 'Update…' : 'Check Now';
}
$('updBtn').onclick = () => (rt.update ? installUpdate() : checkUpdate(true));
$('openSite').onclick = () => api('openUrl', { url: 'https://github.com/' + (rt.info.updateRepo || '') }).catch(() => {});
function extraBanners() {
  const u = rt.update;
  return u && state.skipVersion !== u.version ? [`<div class="banner"><div class="banner-text"><b>V2Link ${esc(u.version)} is available</b><span>You have ${esc(rt.info.version)}. The update installs in a few seconds.</span></div><button class="btn gray" id="updSkip">Later</button><button class="btn filled" id="updGo">Update</button></div>`] : [];
}
function bindExtraBanners() {
  if ($('updGo')) $('updGo').onclick = installUpdate;
  if ($('updSkip')) $('updSkip').onclick = () => { state.skipVersion = rt.update.version; save(); renderBanners(); };
}
async function installUpdate() {
  const u = rt.update; if (!u) return;
  if (!u.exe || !u.sha) { api('openUrl', { url: u.page }); return; }
  const notes = String(u.notes || '').slice(0, 600);
  if (!(await confirmBox(`Update to V2Link ${u.version}?`, (notes ? notes + '\n\n' : '') + 'V2Link downloads the new version from GitHub, checks it, and restarts. If you are connected, it connects again.', { ok: 'Update' }))) return;
  $('updBtn').disabled = true; $('updSub').textContent = 'Downloading…';
  try {
    state.resumeAfterRestart = rt.connected; save();
    await api('installUpdate', { exe: u.exe, sha: u.sha, proxyPort: updProxy() });
    await api('quit');
  } catch (e) {
    state.resumeAfterRestart = false; save();
    toast('Update failed: ' + e.message, 'err');
    $('updBtn').disabled = false; renderUpdate();
  }
}
function onUpdateProgress(p) { $('updSub').textContent = `Downloading… ${Math.round(p * 100)}%`; }

async function afterInit() {
  applyIntegrations();
  renderUpdate();
  const dueUpd = () => S().autoCheckUpdate !== false && Date.now() - (state.updateCheckedAt || 0) > 20 * 3600e3;
  setTimeout(() => { if (dueUpd()) checkUpdate(false); }, 15000);
  setInterval(() => { if (dueUpd()) checkUpdate(false); }, 3600e3);
  if (rt.info.link) setTimeout(() => openLink(rt.info.link), 300);
  state.lan = normalizeLan(state.lan);
  renderTools();
  if (state.lan.on) await lanApplyNow();
}
