// Settings groups and presets, the look, pausing the VPN, double VPN, unknown networks, data used, and the tools
// (check-up, services, ping and route, devices).
'use strict';

// =====================================================================
// Settings: one group at a time, or a search through all of them
// =====================================================================
function openSet(name) { rt.setTab = name || rt.setTab || 'general'; $('setSearch').value = ''; findSets(); $$('button', $('setNav')).forEach((b) => b.classList.toggle('active', b.dataset.set === rt.setTab)); $$('.set', $('setBody')).forEach((s) => s.classList.toggle('active', s.dataset.set === rt.setTab)); $('setBody').scrollTop = 0; }
function findSets() {
  const q = $('setSearch').value.trim().toLowerCase(), body = $('setBody'); body.classList.toggle('finding', !!q); $('setNav').style.opacity = q ? .4 : 1;
  $$('.row', body).forEach((r) => r.classList.toggle('miss', !!q && !q.split(/\s+/).every((w) => r.textContent.toLowerCase().includes(w))));
}
$('setSearch').addEventListener('input', findSets);
$$('button', $('setNav')).forEach((b) => { b.title = b.textContent; b.onclick = () => openSet(b.dataset.set); });
pages.settings = { show: (tab) => { openSet(tab); renderPresets(); renderLook(); renderHop(); renderUnknown(); } };

// ---------- presets: the best settings for one purpose, nothing hidden: the question lists what changes ----------
const PRESETS2 = [
  { id: 'daily', icon: 'home', name: 'Every day', text: 'Browsing, video and chat. Steady, quiet, ads blocked.', set: { adblock: true, blockQuic: false, keepWarm: true, udpServer: '', fragment: false, tunLeak: true, tunQuic: false, dnsRemote: 'cloudflare', dnsViaVpn: true, dnsEncrypted: true, autoBy: 'ping', autoEvery: 5 } },
  { id: 'games', icon: 'pad', name: 'Games and calls', text: 'Lowest ping. Calls and games take the best way, and the PC gets out of their way.', set: { mode: 'tun', udpServer: 'auto', autoBy: 'voice', autoEvery: 10, mux: false, keepWarm: true, fragment: false, tunQuic: false, tunLeak: true }, links: { pace: true }, boost: true, admin: true },
  { id: 'private', icon: 'shieldok', name: 'Strict privacy', text: 'Everything through the VPN, nothing around it, dangerous sites blocked.', set: { mode: 'tun', routing: 'all', tunLeak: true, tunIpv6: true, dnsRemote: 'quad9', dnsViaVpn: true, dnsEncrypted: true, dnsIpv6: false, adblock: true, udpServer: '', accessLog: false, allowLan: false }, kill: true, admin: true },
  { id: 'filter', icon: 'cut', name: 'Heavy filtering', text: 'For networks that break VPN connections: disguises the start of each one and recovers faster.', set: { fragment: true, fragPackets: 'tlshello', fragLength: '100-200', fragInterval: '10-20', blockQuic: true, tunQuic: false, keepWarm: true, dnsRemote: 'cloudflare', dnsViaVpn: true, dnsEncrypted: true } },
];
const SET_NAMES = { mode: 'Mode', adblock: 'Block ads', blockQuic: 'Block QUIC', keepWarm: 'Keep the tunnel warm', udpServer: 'Voice and games', fragment: 'Fragment', fragPackets: 'Fragment packets', fragLength: 'Fragment length', fragInterval: 'Fragment interval', tunLeak: 'Prevent DNS leaks', tunQuic: 'Allow QUIC', tunIpv6: 'Tunnel IPv6', dnsRemote: 'DNS for VPN sites', dnsViaVpn: 'DNS through the VPN', dnsEncrypted: 'Encrypted DNS', dnsIpv6: 'IPv6 answers', autoBy: 'Auto chooses by', autoEvery: 'Auto checks every', mux: 'One shared connection', routing: 'Everything without a rule', accessLog: 'Record visited sites', allowLan: 'Share with other devices' };
const say = (k, v) => (v === true ? 'on' : v === false ? 'off' : k === 'mode' ? { tun: 'Whole PC', proxy: 'System Proxy', manual: 'Ports Only' }[v] : k === 'udpServer' ? { '': 'same as main', direct: 'direct', auto: 'best for voice' }[v] ?? 'another server' : k === 'autoBy' ? { ping: 'ping', down: 'download', up: 'upload', voice: 'voice' }[v] : k === 'autoEvery' ? v + ' min' : k === 'routing' ? { all: 'VPN', 'bypass-country': 'VPN except my country', selected: 'direct' }[v] : k === 'dnsRemote' ? (V2Common.dnsFind(S(), v) || { name: v }).name : String(v));
function presetDiff(p) {
  const d = Object.entries(p.set).filter(([k, v]) => S()[k] !== v).map(([k, v]) => `${SET_NAMES[k] || k}: ${say(k, S()[k])} → ${say(k, v)}`);
  if (p.links && Object.entries(p.links).some(([k, v]) => LK()[k] !== v)) d.push('Keep the ping low: off → on');
  if (p.boost && !boostCfg().on) d.push('Game Boost: off → on'); if (p.kill && !state.firewall.killSwitch) d.push('Kill switch: off → on'); return d;
}
function renderPresets() {
  $('presets').innerHTML = PRESETS2.map((p) => `<button class="mode-card${presetDiff(p).length ? '' : ' active'}" data-pre="${p.id}">${icon(p.icon)}<b>${p.name}</b><small>${p.text}</small></button>`).join('');
  $$('[data-pre]', $('presets')).forEach((b) => { b.onclick = async () => {
    const p = PRESETS2.find((x) => x.id === b.dataset.pre), d = presetDiff(p); if (!d.length) { toast('These settings are already on', 'ok'); return; }
    if (!(await confirmBox(p.name, d.join('\n') + (p.admin && !rt.info.admin ? '\n\nWhole PC mode needs administrator rights, so V2Link restarts.' : ''), { ok: 'Use these' }))) return;
    if (p.links) { Object.assign(LK(), p.links); linksApply(); } if (p.boost) { state.boost = { ...boostCfg(), on: true }; boostSend(); }
    saveSettings({ ...p.set }); if (p.admin && !rt.info.admin) { elevate(true); return; } if (p.kill && !state.firewall.killSwitch) await applyKillSwitch(true, true);
    renderSettings(); renderPresets(); renderHop(); toast(`${p.name}: done`, 'ok');
  }; });
}

// ---------- look ----------
const ACCENTS = [['silver', '#c9ced6'], ['blue', '#4b8ef5'], ['green', '#2fbf83'], ['violet', '#8d6cf0'], ['amber', '#e0a13c'], ['rose', '#e2688f']];
function renderLook() {
  $('accents').innerHTML = ACCENTS.map(([n, c]) => `<button class="swatch${(S().accent || 'silver') === n ? ' active' : ''}" style="--c:${c}" data-acc="${n}" title="${n[0].toUpperCase() + n.slice(1)}"></button>`).join('');
  $$('[data-acc]').forEach((b) => { b.onclick = () => { saveSettings({ accent: b.dataset.acc }); applyTheme(S().theme); renderLook(); }; });
  seg($('motionSeg'), S().motion === 'off' ? 'off' : 'auto'); $('hideIp').checked = !!S().hideIp;
}
onSeg($('motionSeg'), (v) => { saveSettings({ motion: v }); applyTheme(S().theme); });
$('hideIp').addEventListener('change', (e) => saveSettings({ hideIp: e.target.checked }));
$('sIp').onclick = () => { if (rt.connected && rt.ip) copy(rt.ip); };

// ---------- double VPN ----------
function renderHop() {
  const s = S(), main = activeProfile(), list = state.profiles.filter((p) => !isNotice(p) && p.outbound && (!main || p.id !== main.id)); if (s.hopServer && !state.profiles.some((p) => p.id === s.hopServer)) s.hopServer = '';
  $('hopServer').innerHTML = '<option value="">Off</option>' + list.map((p) => `<option value="${esc(p.id)}">${esc(p.name)}</option>`).join(''); $('hopServer').value = s.hopServer || '';
  $('hopSub').textContent = s.hopServer ? 'You → this server → the server you connect to → the internet. Slower, but neither server sees both ends' : 'First through this server, then through the one you connect to';
}
$('hopServer').addEventListener('change', (e) => { saveSettings({ hopServer: e.target.value }); renderHop(); });

// =====================================================================
// Pause the VPN for a while
// =====================================================================
let pauseTimer = null;
$('pauseVpn').onclick = (e) => { if (rt.pausedUntil) { resumeVpn(); return; } const r = e.currentTarget.getBoundingClientRect(); showMenu(r.left - 150, r.bottom + 6, [{ head: 'Pause the VPN for' }, ...[[5, '5 minutes'], [15, '15 minutes'], [60, '1 hour'], [240, '4 hours']].map(([m, t]) => ({ label: t, icon: 'pause', action: () => pauseVpn(m) }))]); };
async function pauseVpn(min) {
  if (state.firewall.killSwitch && !(await confirmBox('The kill switch is on', 'While the VPN is paused the kill switch keeps the internet closed. Turn the kill switch off first if you want to browse without the VPN.', { ok: 'Pause anyway' }))) return;
  await disconnect(true); rt.pausedUntil = Date.now() + min * 60000; clearTimeout(pauseTimer); pauseTimer = setTimeout(resumeVpn, min * 60000); renderHome(); renderSide();
}
function resumeVpn() { clearTimeout(pauseTimer); rt.pausedUntil = null; if (!rt.connected) connect(); else render(); }
{ const on = $('power').onclick; $('power').onclick = () => { if (rt.pausedUntil) resumeVpn(); else on(); }; }

// =====================================================================
// Networks this PC doesn't know
// =====================================================================
let netSeen = '';
async function renderUnknown() { $('autoUnknown').checked = !!S().autoUnknown; }
$('autoUnknown').addEventListener('change', async (e) => { const on = e.target.checked; if (on) { const n = await api('netNames').catch(() => []); state.knownNets = [...new Set([...(state.knownNets || []), ...n.map((x) => x.name)])]; toast(n.length ? `${n.map((x) => x.name).join(', ')} ${n.length === 1 ? 'is a network' : 'are networks'} you know. On any other one the VPN turns on` : 'The VPN turns on when this PC joins a new network', 'ok'); } saveSettings({ autoUnknown: on }); });
async function netTick() {
  if (!S().autoUnknown || rt.busy) return; const n = (await api('netNames').catch(() => [])).map((x) => x.name), key = n.join('|'); if (key === netSeen) return; netSeen = key;
  const fresh = n.filter((x) => !(state.knownNets || []).includes(x)); if (!fresh.length || rt.connected || rt.pausedUntil) return;
  await connect(); if (!rt.connected) return; api('notify', { title: 'V2Link is on', text: `${fresh[0]} is a new network, so the VPN was turned on.` }).catch(() => {});
  if (!document.hidden && (await confirmBox(`Do you trust “${fresh[0]}”?`, 'The VPN is on because this network is new. If it is your own or a friend’s, V2Link can leave it alone next time.', { ok: 'I trust it', cancel: 'Keep protecting me' }))) { state.knownNets = [...(state.knownNets || []), fresh[0]]; save(); }
}
setInterval(() => netTick().catch(() => {}), 15000);

// =====================================================================
// Servers: favourites, and "No VPN"
// =====================================================================
const favs = () => (state.favs = state.favs || []);
const _sorted = sortedProfiles;
sortedProfiles = function (list) { const f = new Set(favs()); return f.size ? _sorted(list).slice().sort((a, b) => f.has(b.id) - f.has(a.id)) : _sorted(list); }; // eslint-disable-line no-func-assign
const _servers = renderServers;
renderServers = function () { // eslint-disable-line no-func-assign
  _servers(); const box = $('serverGroups'), f = new Set(favs());
  $$('.server[data-id]', box).forEach((row) => {
    const id = row.dataset.id; if (id === 'auto') return; const acts = row.querySelector('.server-actions'), on = f.has(id); if (!acts) return;
    acts.insertAdjacentHTML('afterbegin', `<button class="mini star${on ? ' on' : ''}" data-fav title="${on ? 'Remove from favourites' : 'Keep at the top'}">${icon('star')}</button>`); if (on) row.querySelector('.row-title').insertAdjacentHTML('beforeend', ` ${icon('star', 'fav')}`);
    acts.querySelector('[data-fav]').onclick = (e) => { e.stopPropagation(); state.favs = on ? favs().filter((x) => x !== id) : [...favs(), id]; save(); renderServers(); };
  });
  if ($('search').value.trim()) return;
  box.insertAdjacentHTML('beforeend', `<div class="section-label">Without a server</div><div class="group"><div class="row server${state.activeId === 'direct' ? ' active' : ''}${state.activeId === 'direct' && rt.connected ? ' connected' : ''}" data-none><span class="check">${icon('check')}</span><span class="row-main"><span class="row-title">No VPN</span><span class="row-sub">V2Link’s DNS, block lists, rules and two connections at once, with your own address. With Fragment on, it opens some filtered sites too</span></span></div></div>`);
  box.querySelector('[data-none]').onclick = () => selectServer('direct');
};

// =====================================================================
// Activity: data used
// =====================================================================
async function useLoad(days) { rt.use = rt.use || {}; const r = await api('dataUse', { days }).catch(() => null); if (r) rt.use[days] = r; return rt.use[days]; }
async function renderHomeUse() {
  if (rt.page !== 'home' || document.hidden) return; const u = await useLoad(1); if (!u) return; const rows = u.rows.slice(0, 6), top = Math.max(1, ...rows.map((r) => r.bytes));
  $('homeUsage').innerHTML = rows.length ? rows.map((r) => `<div class="row use-row" style="min-height:42px">${appIcon(r.path, r.name)}<span class="row-main"><span class="row-title">${esc(r.name)}</span><span class="bar"><i style="width:${Math.max(2, r.bytes / top * 100)}%;background:var(--accent)"></i></span></span><span class="row-value num">${bytes(r.bytes)}</span></div>`).join('') : '<div class="empty-row">V2Link starts counting now.</div>'; loadIcons(rows.map((r) => r.path));
}
const _network = renderNetwork;
renderNetwork = function (soft) { // eslint-disable-line no-func-assign
  const use = rt.netView === 'usage'; $('usageDays').classList.toggle('hidden', !use);
  if (!use) { _network(soft); return; }
  const v = rt.netView; rt.netView = 'sites'; if (!soft) _network(); rt.netView = v; seg($('netView'), v); $('netFilter').classList.add('hidden'); renderUse();
};
async function renderUse() {
  const days = rt.useDays || 1; seg($('usageDays'), String(days)); const u = await useLoad(days); if (!u || rt.netView !== 'usage') return;
  const q = $('netSearch').value.trim().toLowerCase(), rows = u.rows.filter((r) => !q || `${r.name} ${r.path}`.toLowerCase().includes(q)), top = Math.max(1, ...u.rows.map((r) => r.bytes)), all = u.rows.reduce((a, r) => a + r.bytes, 0);
  const spark = (d) => { const m = Math.max(1, ...d); return `<svg viewBox="0 0 ${d.length * 5} 20" style="width:${Math.min(150, d.length * 5)}px;height:20px" preserveAspectRatio="none">${d.map((x, i) => `<rect x="${i * 5}" y="${20 - Math.max(1, x / m * 19)}" width="3.500" height="${Math.max(1, x / m * 19)}" rx="1" fill="var(--accent)" stroke="none" opacity="${x ? .85 : .2}"/>`).join('')}</svg>`; };
  $('netTable').innerHTML = rows.length ? `<thead><tr><th>App</th><th class="num">Data</th><th style="width:36%">Share</th>${days > 1 ? '<th>Day by day</th>' : ''}</tr></thead><tbody>${rows.map((r) => `<tr><td><div class="appcell">${appIcon(r.path, r.name)}<span>${esc(r.name)}<br><span class="sub">${esc(r.path.split('\\').pop())}</span></span></div></td><td class="num">${bytes(r.bytes)}</td><td><div class="bar" style="height:6px"><i style="width:${Math.max(1, r.bytes / top * 100)}%"></i></div></td>${days > 1 ? `<td title="${r.days.map(bytes).join(' · ')}">${spark(r.days)}</td>` : ''}</tr>`).join('')}</tbody>` : '<tbody><tr><td><div class="empty-row">Nothing counted yet. V2Link counts while it is running.</div></td></tr></tbody>';
  $('netNote').textContent = rows.length ? `${bytes(all)} altogether, download and upload. Counted while V2Link runs${u.since ? ', since ' + new Date(u.since).toLocaleDateString() : ''}. Small differences to other counters are normal.` : ''; loadIcons(rows.map((r) => r.path));
}
$$('button', $('usageDays')).forEach((b) => { b.onclick = () => { rt.useDays = +b.dataset.v; renderUse(); }; });
$('homeUsageAll').onclick = () => go('network:usage');
setInterval(renderHomeUse, 10000); ready.push(() => setTimeout(renderHomeUse, 1500));

// =====================================================================
// Tools
// =====================================================================
const openTool = pageTabs('tools', 'toolTab', 'speed', (t) => { if (t === 'services') renderSvc(); if (t === 'ping') renderPingWay(); if (t === 'speed') dial.draw(); if (t === 'servers') renderBench(); });
pages.tools = { show: (tab) => openTool(tab), hide: () => pingStop() };
const dial = new Dial($('speedDial'));
new MutationObserver(() => { const v = parseFloat($('speedNow').textContent), mb = /^Mbps/.test($('speedUnit').textContent); dial.set(mb && v > 0 ? v : 0); }).observe($('speedNow'), { childList: true, characterData: true, subtree: true });

// ---------- check-up ----------
const checkRow = (sev, t, s, fix) => ({ sev, t, s, fix });
async function checkup() {
  const rows = [], P = probePorts(); $('checkStart').disabled = true; $('checkList').classList.remove('hidden'); let step = 'Looking at your connection…';
  const draw = (done) => { $('checkList').innerHTML = rows.map((r, i) => `<div class="row"><span class="row-icon ${r.sev}">${icon(r.sev === 'good' ? 'check' : r.sev === 'mid' ? 'info' : 'x')}</span><span class="row-main"><span class="row-title">${esc(r.t)}</span><span class="row-sub">${esc(r.s)}</span></span>${r.fix ? `<button class="btn tinted small" data-cf="${i}">${esc(r.fix[0])}</button>` : ''}</div>`).join('') + (done ? '' : `<div class="row plain"><span class="spin-dot"></span><span class="row-main"><span class="row-sub">${step}</span></span></div>`); $$('[data-cf]').forEach((b) => { b.onclick = () => rows[+b.dataset.cf].fix[1](); }); };
  const next = (s) => { step = s; draw(); }; draw();
  const own = rt.connected ? await api('realtest', { port: P.direct }).catch(() => null) : null, net = await api('netPing', { host: '1.1.1.1' }).catch(() => null);
  rows.push(net && net.ms != null ? checkRow('good', 'The internet works', `Answers in ${net.ms} ms without the VPN`) : checkRow('mid', 'No answer to a ping', 'Some networks block pings. The next steps show whether that matters.'));
  if (rt.connected) {
    next('Asking the world for your address…'); const vpn = await api('realtest', { port: P.vpn }).catch(() => null), sys = await api('realtest', { port: S().mode === 'tun' ? 0 : S().mode === 'proxy' ? S().httpPort : P.vpn }).catch(() => null), none = activeProfile() && activeProfile().none;
    rows.push(vpn ? checkRow('good', none ? 'V2Link’s way out works' : `The VPN works: ${regionName(vpn.loc) || vpn.loc}`, `Sites see ${vpn.ip}. Answers take ${vpn.ms} ms`) : checkRow('bad', 'The VPN server does not answer', 'You are connected, but nothing comes back. Try another server.', ['Servers', () => go('servers')]));
    if (vpn && own && !none) rows.push(own.ip === vpn.ip ? checkRow('bad', 'Your own address is visible', 'Traffic through the VPN comes out at your own address. This server does not hide you.') : checkRow('good', 'Your own address stays hidden', `${own.loc ? regionName(own.loc) : 'Your home'} is not what sites see through the VPN`));
    if (vpn && sys && S().mode === 'tun' && !none) rows.push(sys.ip === vpn.ip ? checkRow('good', 'Every program goes through the VPN', 'A program that knows nothing about V2Link came out at the VPN server') : S().routing === 'all' ? checkRow('bad', 'Something goes around the VPN', `A program without proxy settings came out at ${sys.ip}`) : checkRow('mid', 'Some traffic connects directly', 'That follows your routing choice.', ['Routing', () => go('rules')]));
    next('Checking IPv6…'); const six = await api('netSix').catch(() => false); rows.push(six ? checkRow('bad', 'IPv6 goes around the VPN', S().mode === 'tun' ? 'Turn on “Tunnel IPv6 too”.' : 'In System Proxy mode only apps that follow the proxy are covered. Whole PC mode closes this.', ['Fix', () => (S().mode === 'tun' ? saveSettings({ tunIpv6: true }) : setMode('tun'))]) : checkRow('good', 'No way around over IPv6', 'Nothing leaves this PC over IPv6 outside the VPN'));
    rows.push(S().mode === 'tun' ? (S().tunLeak ? checkRow('good', 'DNS questions stay in the tunnel', 'V2Link answers them, and blocks programs that ask somewhere else') : checkRow('mid', 'Programs can ask other DNS servers', 'Your provider could see which sites you look up.', ['Fix', () => saveSettings({ tunLeak: true })])) : checkRow('mid', 'DNS of other programs is not covered', 'Browsers ask through V2Link. Programs that ignore the proxy setting ask your provider.', ['Whole PC mode', () => setMode('tun')]));
  } else { rows.push(checkRow('mid', 'The VPN is off', 'Connect and check again to test for leaks.', ['Connect', () => connect()])); }
  next('Checking the clock…'); const off = await api('netClock', { port: rt.connected ? P.vpn : 0 }).catch(() => null); if (off != null) rows.push(Math.abs(off) < 45 ? checkRow('good', 'The clock is right', Math.abs(off) < 2 ? 'Less than 2 seconds off' : `${Math.abs(off)} seconds off`) : checkRow('bad', `The clock is ${Math.abs(off) < 120 ? Math.abs(off) + ' seconds' : Math.round(Math.abs(off) / 60) + ' minutes'} ${off > 0 ? 'ahead' : 'behind'}`, 'VMess servers and many secure sites refuse a wrong clock. Turn on “Set time automatically” in Windows.'));
  rows.push(state.firewall.killSwitch ? checkRow('good', 'The kill switch is on', 'If the VPN drops, nothing leaves this PC') : checkRow('mid', 'The kill switch is off', 'If the VPN drops, programs go on with your own address.', ['Turn on', () => applyKillSwitch(true)]));
  const bad = rows.filter((r) => r.sev === 'bad').length, mid = rows.filter((r) => r.sev === 'mid').length; $('checkTitle').textContent = bad ? `${bad} ${bad === 1 ? 'thing needs' : 'things need'} attention` : mid ? 'It works. Some things could be tighter' : 'Everything is fine, and nothing leaks'; $('checkText').textContent = `Checked at ${new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`; $('checkStart').disabled = false; $('checkStart').textContent = 'Check again'; draw(true);
}
$('checkStart').onclick = checkup;

// ---------- services ----------
const SERVICES = [['YouTube', 'www.youtube.com'], ['Google', 'www.google.com'], ['Instagram', 'www.instagram.com'], ['WhatsApp', 'web.whatsapp.com'], ['Telegram', 'web.telegram.org'], ['X', 'x.com'], ['Facebook', 'www.facebook.com'], ['TikTok', 'www.tiktok.com'], ['Discord', 'discord.com'], ['Reddit', 'www.reddit.com'], ['Claude', 'claude.ai'], ['ChatGPT', 'chatgpt.com'], ['Gemini', 'gemini.google.com'], ['GitHub', 'github.com'], ['Netflix', 'www.netflix.com'], ['Spotify', 'open.spotify.com'], ['Twitch', 'www.twitch.tv'], ['Steam', 'store.steampowered.com'], ['Epic Games', 'store.epicgames.com'], ['PlayStation', 'www.playstation.com'], ['Xbox', 'www.xbox.com'], ['Wikipedia', 'www.wikipedia.org'], ['Zoom', 'zoom.us'], ['PayPal', 'www.paypal.com']];
rt.svc = {};
const svcWord = (r) => (!r ? ['', 'not tested', ''] : r === 'busy' ? ['busy', 'testing…', ''] : !r.ok ? ['off', 'no answer', 'bad'] : r.status === 403 || r.status === 451 || r.status === 429 ? ['wait', 'refuses this address', 'mid'] : r.status >= 500 ? ['wait', 'has a problem', 'mid'] : ['on', `opens, ${r.ms} ms`, '']);
function renderSvc() {
  $('svcGrid').innerHTML = SERVICES.map(([n, h]) => { const [dot, text, cls] = svcWord(rt.svc[h]); return `<div class="svc" title="${h}">${dot === 'busy' ? '<span class="spin-dot"></span>' : `<span class="sdot ${dot}"></span>`}<div><b>${n}</b><small class="${cls}">${text}</small></div></div>`; }).join('');
  $('svcStart').textContent = rt.connected ? 'Test through the VPN' : 'Test without the VPN';
}
$('svcStart').onclick = async () => {
  if (rt.svcBusy) return; rt.svcBusy = true; $('svcStart').disabled = true; const port = rt.connected ? probePorts().vpn : 0; for (const [, h] of SERVICES) rt.svc[h] = 'busy'; renderSvc(); const q = SERVICES.slice();
  await Promise.all(Array.from({ length: 6 }, async () => { while (q.length) { const [, h] = q.shift(); let r = null; for (let i = 0; i < 2 && !(r && r.ok); i++) r = await api('probe', { url: 'https://' + h + '/', port, timeout: 10000 }).catch(() => ({ ok: false })); rt.svc[h] = r || { ok: false }; if (rt.page === 'tools') renderSvc(); } }));
  const ok = SERVICES.filter(([, h]) => svcWord(rt.svc[h])[0] === 'on').length; $('svcNote').textContent = `${ok} of ${SERVICES.length} open ${rt.connected ? 'through ' + ((activeProfile() || {}).name || 'the VPN') : 'without the VPN'}. “Open” means the site answered; an account can still be limited by country.`; rt.svcBusy = false; $('svcStart').disabled = false; renderSvc();
};

// ---------- ping and route ----------
const pingChart = new LiveChart($('pingChart'), { size: 60, floor: 60, format: (v) => Math.round(v) + ' ms', lost: true, lines: [{ name: 'ping', color: '--down' }] });
rt.ping2 = { on: false, way: 'ping', list: [] };
function renderPingWay() { const w = rt.ping2.way; seg($('pingWay'), w); $('pingCard').classList.toggle('hidden', w !== 'ping'); $('traceList').classList.toggle('hidden', w !== 'trace' || !$('traceList').innerHTML); $('pingGo').textContent = w === 'trace' ? 'Trace' : rt.ping2.on ? 'Stop' : 'Start'; pingChart.draw(); }
onSeg($('pingWay'), (v) => { pingStop(); rt.ping2.way = v; renderPingWay(); });
function pingStop() { rt.ping2.on = false; clearTimeout(rt.ping2.t); if ($('pingGo') && rt.ping2.way === 'ping') $('pingGo').textContent = 'Start'; }
function pingStats() { const v = rt.ping2.list, ok = v.filter((x) => x != null), j = ok.slice(1).map((x, i) => Math.abs(x - ok[i])); $('pingStats').innerHTML = v.length ? `<span>Now <b>${v[v.length - 1] == null ? 'lost' : v[v.length - 1] + ' ms'}</b></span><span>Best <b>${ok.length ? Math.min(...ok) : '—'}</b></span><span>Average <b>${ok.length ? Math.round(ok.reduce((a, b) => a + b, 0) / ok.length) : '—'}</b></span><span>Worst <b>${ok.length ? Math.max(...ok) : '—'}</b></span><span>Jitter <b>${j.length ? Math.round(j.reduce((a, b) => a + b, 0) / j.length) : 0} ms</b></span><span>Lost <b class="${v.length - ok.length ? 'bad' : ''}">${Math.round((v.length - ok.length) / v.length * 100)}%</b></span>${rt.ping2.tcp ? '<span>measured with connections, it ignores pings</span>' : ''}` : ''; }
async function pingRun() {
  const host = $('pingHost').value.trim().replace(/^[a-z]+:\/\//i, '').replace(/[/:].*$/, '') || '1.1.1.1', P = rt.ping2;
  if (P.way === 'trace') {
    const box = $('traceList'); box.classList.remove('hidden'); box.innerHTML = '<div class="row plain"><span class="spin-dot"></span><span class="row-main"><span class="row-sub">Asking every router on the way…</span></span></div>'; $('pingGo').disabled = true;
    try { const r = await api('netTrace', { host }), top = Math.max(1, ...r.hops.map((h) => h.ms || 0)); box.innerHTML = r.hops.map((h) => `<div class="row use-row" style="min-height:42px"><span class="num muted" style="width:20px;text-align:right">${h.n}</span>${h.ip ? ccBadge(h.cc) || '<span class="cc">··</span>' : '<span class="cc">··</span>'}<span class="row-main"><span class="row-title">${h.ip ? esc(h.name || h.ip) : '<span class="muted">does not answer</span>'}</span>${h.ms != null ? `<span class="bar"><i style="width:${Math.max(1, h.ms / top * 100)}%;background:var(--accent)"></i></span>` : ''}</span><span class="row-value num">${h.ms != null ? h.ms + ' ms' : ''}</span></div>`).join('') + (r.reached ? '' : '<div class="empty-row">The last part of the way doesn’t answer. Many hosts hide it, so this alone is no problem.</div>'); } catch (e) { box.innerHTML = `<div class="empty-row">${esc(e.message)}</div>`; }
    $('pingGo').disabled = false; return;
  }
  if (P.on) { pingStop(); return; }
  P.on = true; P.list = []; P.tcp = false; pingChart.clear(); pingStats(); $('pingGo').textContent = 'Stop';
  const step = async () => { if (!P.on) return; const t = Date.now(); let r; try { r = await api('netPing', { host, tcp: P.tcp }); } catch (e) { toast(e.message, 'err'); pingStop(); return; } if (!P.on) return; if (r.ms == null && !P.tcp && P.list.length === 2 && P.list.every((x) => x == null)) { P.tcp = true; P.list = []; pingChart.clear(); } P.list.push(r.ms); if (P.list.length > 600) P.list.shift(); pingChart.push([r.ms]); pingStats(); P.t = setTimeout(step, Math.max(0, 1000 - (Date.now() - t))); }; step();
}
$('pingGo').onclick = pingRun; $('pingHost').addEventListener('keydown', (e) => { if (e.key === 'Enter') pingRun(); });

// ---------- devices ----------
const DEV_ICON = { Router: 'wifi', 'This PC': 'monitor', Printer: 'print', Camera: 'eye', Speaker: 'mic', 'iPhone or iPad': 'phone', 'Android device': 'phone', 'Phone or tablet': 'phone', 'Chromecast or Android TV': 'monitor', 'Windows PC': 'monitor', 'Windows PC or storage': 'monitor', 'Linux device': 'term' };
hostEvents.devices = (p) => { const b = $('devBar'); if (b) b.style.width = p + '%'; };
$('devStart').onclick = async () => {
  $('devStart').disabled = true; $('devList').innerHTML = '<div class="row plain"><span class="spin-dot"></span><span class="row-main"><span class="row-sub">Calling every address on your network…</span><span class="bar" style="margin-top:6px;flex:none"><i id="devBar"></i></span></span></div>';
  try {
    const list = await api('netDevices', {}), known = (state.devices = state.devices || {}); $('devList').innerHTML = list.map((d) => { const n = known[d.mac] && known[d.mac].name, fresh = d.mac && !known[d.mac] && Object.keys(known).length; return `<div class="row" data-mac="${esc(d.mac)}"><span class="row-icon${d.me ? ' live' : ''}">${icon(DEV_ICON[d.kind] || 'plug')}</span><span class="row-main"><span class="row-title">${esc(n || d.name || d.kind)}${fresh ? '<span class="badge warn">new</span>' : ''}</span><span class="row-sub">${esc([n || d.name ? d.kind : '', d.ip, d.mac].filter(Boolean).join(' · '))}</span></span>${d.mac ? `<button class="mini" title="Give it a name">${icon('more')}</button>` : ''}</div>`; }).join('');
    for (const d of list) if (d.mac && !known[d.mac]) known[d.mac] = { at: Date.now() }; save();
    $$('[data-mac]', $('devList')).forEach((r) => { const b = r.querySelector('.mini'), mac = r.dataset.mac; if (b) b.onclick = () => { inputSheet('Name this device', [{ id: 'n', label: 'Name', placeholder: 'My phone' }], '', (v) => { known[mac] = { ...known[mac], name: v.n.trim().slice(0, 40) }; save(); r.querySelector('.row-title').textContent = known[mac].name || 'Device'; }); $('inSave').textContent = 'Save'; }; });
  } catch (e) { $('devList').innerHTML = `<div class="empty-row">${esc(e.message)}</div>`; }
  $('devStart').disabled = false; $('devStart').textContent = 'Scan again';
};
