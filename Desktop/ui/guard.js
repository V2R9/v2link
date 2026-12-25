// Firewall page: "Ask to connect". The engine (Guard.cs) owns the rules and the waiting list; this shows and changes them.
'use strict';
rt.guard = { mode: 'off', rules: [], waiting: [], lan: true, dns: true, windows: true, popup: true };
const GUARD_NAME = { off: 'Off', notify: 'Tell me', ask: 'Ask me', lock: 'Lock' };
const GUARD_ACT = { allow: ['Allowed', 'proxy'], vpn: ['VPN only', 'server'], block: ['Blocked', 'block'] };
const guardOn = () => rt.guard.mode !== 'off';
const ago = (t) => { const s = Math.max(0, (Date.now() - t) / 1000); return s < 60 ? 'just now' : s < 3600 ? Math.round(s / 60) + ' min ago' : s < 86400 ? Math.round(s / 3600) + ' h ago' : new Date(t).toLocaleDateString(); };
const left = (t) => { const m = Math.ceil((t - Date.now()) / 60000); return m <= 0 ? 'ending' : m < 60 ? m + ' min left' : Math.round(m / 60) + ' h left'; };

async function guardLoad() {
  try { rt.guard = await api('guardGet'); } catch (e) { return; }
  $('homeGuard').value = rt.guard.mode;
  guardBadge();
  if (rt.page === 'firewall') renderGuard();
}
function guardBadge() {
  const n = (rt.guard.waiting || []).filter((w) => !w.muted).length, b = $('navFw');
  const c = n ? 'hot' : guardOn() || state.firewall.killSwitch ? 'live' : ''; if (b.className !== c) b.className = c;
  txt(b, n ? n : guardOn() || state.firewall.killSwitch ? 'on' : '');
}
async function guardSet(patch) {
  try { rt.guard = await api('guardSet', patch); } catch (e) { toast(e.message, 'err'); }
  await guardLoad();
}
async function guardMode(v) {
  if (v === rt.guard.mode) return;
  const undo = () => { $('homeGuard').value = rt.guard.mode; renderGuard(); };
  if (v !== 'off' && v !== 'notify' && !rt.info.admin) {
    if (await confirmBox('Restart as administrator?', 'Only an administrator can stop other programs from going online. V2Link restarts and turns this on.', { ok: 'Restart' })) { await api('guardSet', { mode: v }).catch(() => {}); elevate(rt.connected); }
    undo(); return;
  }
  if ((v === 'ask' || v === 'lock') && rt.guard.mode !== 'ask' && rt.guard.mode !== 'lock') {
    const online = await api('guardOnline').catch(() => []);
    if (online.length) {
      const names = [...new Set(online.map((p) => p.split('\\').pop().replace(/\.exe$/i, '')))].sort((a, b) => a.localeCompare(b));
      const all = await confirmBox(v === 'lock' ? 'Keep what is online now?' : 'Allow what is online now?', `${names.length} ${names.length === 1 ? 'app is' : 'apps are'} using the internet right now:\n${names.join(', ')}\n\n${v === 'lock' ? 'If you don’t keep them, they go offline at once.' : 'If you don’t, V2Link asks about each of them now.'}`, { ok: 'Allow them', cancel: v === 'lock' ? 'Block them too' : 'Ask about each' });
      if (all) await api('guardAllowOnline').catch((e) => toast(e.message, 'err'));
    }
  }
  await guardSet({ mode: v });
  if (rt.guard.mode === v) toast(v === 'off' ? 'New apps connect without asking' : v === 'notify' ? 'You will hear about new apps' : v === 'ask' ? 'New apps now wait for your OK' : 'Only allowed apps can connect', 'ok');
}
async function guardDecide(path, action, minutes = 0) {
  try { rt.guard = await api('guardRule', { path, action, minutes }); } catch (e) { toast(e.message, 'err'); }
  const n = path.split('\\').pop();
  if (action !== 'forget') toast(`${n}: ${GUARD_ACT[action][0].toLowerCase()}${minutes ? ` for ${minutes < 60 ? minutes + ' minutes' : minutes / 60 + (minutes === 60 ? ' hour' : ' hours')}` : ''}`, action === 'block' ? '' : 'ok');
  guardBadge(); if (rt.page === 'firewall') renderGuard();
}
const destText = (d) => `<span title="${esc(d.ip)}:${d.port} ${esc(d.proto || '')}">${ccBadge(d.cc)}${esc(d.host || d.ip)}${d.port && d.port !== 443 ? ':' + d.port : ''}</span>`;
function guardMenu(x, y, path, name) {
  showMenu(x, y, [
    { head: name },
    { label: 'Allow for 1 hour', icon: 'vpn', action: () => guardDecide(path, 'allow', 60) },
    { label: 'Allow for today', icon: 'vpn', action: () => guardDecide(path, 'allow', 720) },
    { label: 'Only through the VPN', icon: 'lock', action: () => guardDecide(path, 'vpn') },
    '-',
    { label: 'Block for 1 hour', icon: 'block', action: () => guardDecide(path, 'block', 60) },
    { label: 'Show the file', icon: 'folder', action: () => api('reveal', { path }).catch(() => {}) },
  ]);
}

function renderGuard() {
  const g = rt.guard, admin = !!rt.info.admin, tab = rt.tab_firewall || 'ask';
  $('fwAdmin').classList.toggle('hidden', admin || tab === 'log');
  $$('.mode-card', $('guardMode')).forEach((b) => b.classList.toggle('active', b.dataset.v === g.mode));
  const forever = rt.info.autostart === 'admin';
  $('guardNote').innerHTML = g.error && g.error !== 'admin' ? `<span class="bad">${esc(g.error)}</span>` : guardOn() && !admin && g.mode !== 'notify' ? 'Waiting for administrator rights. Nothing is blocked yet.'
    : guardOn() ? `Works while V2Link is running${forever ? ', and V2Link starts with Windows.' : `. <button class="link-btn" id="guardAuto">Start it with Windows</button>`}` : 'Blocking uses Windows’ own filter, so nothing is installed and closing V2Link puts everything back.';
  if ($('guardAuto')) $('guardAuto').onclick = async () => { try { await api('autostart', { on: true, admin: true }); rt.info = await api('info'); toast('V2Link starts with Windows', 'ok'); } catch (e) { toast(e.message, 'err'); } renderGuard(); };
  for (const [id, k] of [['guardWindows', 'windows'], ['guardDns', 'dns'], ['guardLan', 'lan'], ['guardPopup', 'popup']]) $(id).checked = !!g[k];

  // waiting
  const wait = g.waiting || [];
  $('guardWaitBox').classList.toggle('hidden', !wait.length);
  $('guardWaitN').textContent = wait.length > 1 ? `${wait.length} apps` : '';
  $('guardAllowAll').classList.toggle('hidden', wait.length < 2);
  $('guardWait').innerHTML = wait.map((w) => `<div class="ask-card" data-path="${esc(w.path)}" data-name="${esc(w.name)}">${appIcon(w.path, w.name)}
    <div class="who"><b>${esc(w.name)}</b><p>${w.kind === 'new' ? 'Went online for the first time' : `Tried ${w.count > 1 ? w.count + ' times' : 'once'}`}, ${ago(w.last)}${w.muted ? ' · you said “not now”' : ''}</p><div class="dests">${(w.dests || []).slice(0, 5).map(destText).join('')}${(w.dests || []).length > 5 ? `<span>and ${w.dests.length - 5} more</span>` : ''}</div></div>
    <div class="ask-btns">${w.kind === 'new' ? '<button class="btn tinted small" data-d="ok">Fine</button>' : '<button class="btn ok small" data-d="allow">Allow</button>'}<button class="btn gray small" data-d="block">Block</button><button class="mini" data-d="more" title="More">${icon('more')}</button></div></div>`).join('');
  $$('.ask-card', $('guardWait')).forEach((c) => $$('[data-d]', c).forEach((b) => { b.onclick = (e) => { const p = c.dataset.path, d = b.dataset.d; if (d === 'more') guardMenu(e.clientX, e.clientY, p, c.dataset.name); else if (d === 'ok') api('guardMute', { path: p, minutes: 1 }).then(guardLoad); else guardDecide(p, d); }; }));

  // decisions
  const q = $('guardSearch').value.trim().toLowerCase(), f = rt.guardFilter || 'all';
  seg($('guardFilter'), f);
  const list = (g.rules || []).filter((r) => (f === 'all' || r.action === f) && (!q || `${r.name} ${r.path}`.toLowerCase().includes(q))).sort((a, b) => a.name.localeCompare(b.name));
  $('guardRules').innerHTML = list.map((r) => `<div class="row" data-path="${esc(r.path)}" data-name="${esc(r.name)}">${appIcon(r.path, r.name)}<span class="row-main"><span class="row-title">${esc(r.name)}${r.until ? `<span class="badge warn">${left(r.until)}</span>` : ''}${r.missing ? '<span class="badge">file is gone</span>' : ''}</span><span class="row-sub one-line" title="${esc(r.path)}">${esc(r.signer ? r.signer + ' · ' : '')}${esc(r.path)}</span></span>
    <select class="inline-select" data-act>${Object.entries(GUARD_ACT).map(([v, [n]]) => `<option value="${v}"${v === r.action ? ' selected' : ''}>${n}</option>`).join('')}</select><button class="mini del" data-del title="Forget this decision">${icon('x')}</button></div>`).join('')
    || `<div class="empty-row">${(g.rules || []).length ? 'No app matches.' : 'No decisions yet. They appear here when you allow or block an app.'}</div>`;
  $$('.row[data-path]', $('guardRules')).forEach((row) => {
    $$('[data-act]', row)[0].onchange = (e) => guardDecide(row.dataset.path, e.target.value);
    $$('[data-del]', row)[0].onclick = () => guardDecide(row.dataset.path, 'forget');
    row.oncontextmenu = (e) => { e.preventDefault(); guardMenu(e.clientX, e.clientY, row.dataset.path, row.dataset.name); };
  });
  loadIcons([...wait.map((w) => w.path), ...list.map((r) => r.path)]);
}
async function renderGuardLog() {
  const rows = await api('guardLog').catch(() => []), q = $('guardLogSearch').value.trim().toLowerCase();
  const list = rows.filter((r) => !q || `${r.name} ${r.ip} ${r.host || ''} ${r.cc || ''} ${r.cc ? regionName(r.cc) : ''}`.toLowerCase().includes(q)).slice(0, 400);
  const why = { ask: ['No decision yet', 'ask'], block: ['Blocked', 'fw'], vpn: ['Tried without the VPN', 'fw'] };
  $('guardLog').innerHTML = list.length ? `<thead><tr><th>When</th><th>App</th><th>Address</th><th>Country</th><th class="num">Port</th><th>Why</th></tr></thead><tbody>${list.map((r) => { const [t, c] = why[r.why] || ['Stopped', 'fw']; return `<tr><td class="dim">${new Date(r.t).toLocaleTimeString()}</td><td><div class="appcell">${appIcon(r.path, r.name)}<span>${esc(r.name)}${r.n > 1 ? ` <span class="sub">×${r.n}</span>` : ''}</span></div></td><td class="mono">${esc(r.host || r.ip)}${r.inbound ? ' <span class="sub">coming in</span>' : ''}</td><td>${ccBadge(r.cc)}</td><td class="num mono">${r.port} <span class="sub">${esc(r.proto)}</span></td><td><span class="pill ${c}">${t}</span></td></tr>`; }).join('')}</tbody>` : `<tbody><tr><td><div class="empty-row">${rows.length ? 'Nothing matches.' : 'Nothing has been stopped yet.'}</div></td></tr></tbody>`;
  loadIcons(list.map((r) => r.path));
}

// ---------- blocked kinds of sites (lists inside geosite.dat; config.js turns them into rules) ----------
const BLOCK_CATS = [
  ['ads', 'ban', 'Ads and trackers', 'Also saves data and makes pages open faster'],
  ['danger', 'shield', 'Dangerous sites', 'Looks names up at Quad9, which refuses known fraud and malware addresses'],
  ['adult', 'eye', 'Adult sites', 'For a PC that children use too'],
  ['social', 'chat', 'Social media', 'Instagram, TikTok, X, Facebook, Reddit and others'],
  ['video', 'play', 'Video sites', 'YouTube, Netflix, Twitch and others'],
  ['games', 'pad', 'Game sites and stores', 'Steam, Epic, Roblox and others'],
];
const catOn = (id) => (id === 'ads' ? !!S().adblock : id === 'danger' ? S().dnsRemote === 'quad9' : (S().blockCats || []).includes(id));
function renderBlockCats() {
  $('blockCats').innerHTML = BLOCK_CATS.map(([id, ic, t, s]) => `<label class="row"><span class="row-icon">${icon(ic)}</span><span class="row-main"><span class="row-title">${t}</span><span class="row-sub">${s}</span></span><span class="switch"><input type="checkbox" data-cat="${id}" ${catOn(id) ? 'checked' : ''}><i></i></span></label>`).join('');
  $$('[data-cat]', $('blockCats')).forEach((c) => c.addEventListener('change', () => {
    const id = c.dataset.cat, on = c.checked;
    if (id === 'ads') saveSettings({ adblock: on });
    else if (id === 'danger') saveSettings(on ? { dnsBefore: S().dnsRemote, dnsRemote: 'quad9' } : { dnsRemote: S().dnsBefore && S().dnsBefore !== 'quad9' ? S().dnsBefore : 'cloudflare' });
    else saveSettings({ blockCats: on ? [...new Set([...(S().blockCats || []), id])] : (S().blockCats || []).filter((x) => x !== id) });
  }));
}

const fwOpen = pageTabs('firewall', 'fwTab', 'ask', (t) => { renderGuard(); if (t === 'log') renderGuardLog(); if (t === 'lists') { renderBlockCats(); renderFirewall(); } });
pages.firewall = { show: (tab) => { fwOpen(tab); guardLoad(); } };
$$('.mode-card', $('guardMode')).forEach((b) => { b.onclick = () => guardMode(b.dataset.v); });
$('homeGuard').addEventListener('change', (e) => guardMode(e.target.value));
for (const [id, k] of [['guardWindows', 'windows'], ['guardDns', 'dns'], ['guardLan', 'lan'], ['guardPopup', 'popup']]) $(id).addEventListener('change', async (e) => {
  const on = e.target.checked;
  if (!on && k !== 'popup' && k !== 'lan' && !(await confirmBox(k === 'dns' ? 'Stop name lookups?' : 'Stop Windows’ own programs?', k === 'dns' ? 'Most apps can’t open anything without DNS, even the ones you allowed. Whole PC mode answers DNS itself and keeps working.' : 'Windows Update, the clock and certificate checks stop until you allow them one by one.', { ok: 'Stop them', danger: true }))) { e.target.checked = true; return; }
  guardSet({ [k]: on });
});
$('guardAllowAll').onclick = async () => { const w = rt.guard.waiting || []; if (!(await confirmBox(`Allow ${w.length} apps?`, w.map((x) => x.name).join(', '), { ok: 'Allow all' }))) return; for (const x of w) await api('guardRule', { path: x.path, action: 'allow' }).catch(() => {}); guardLoad(); };
$('guardOnline').onclick = async () => { try { const n = await api('guardAllowOnline'); toast(n ? `${n} apps allowed` : 'Every app that is online is already in your list', 'ok'); } catch (e) { toast(e.message, 'err'); } guardLoad(); };
$('guardAdd').onclick = () => pickApp('Add an app', (a) => { showMenu(innerWidth / 2 - 110, innerHeight / 2 - 60, [{ head: a.name }, { label: 'Allow', icon: 'vpn', action: () => guardDecide(a.path, 'allow') }, { label: 'Only through the VPN', icon: 'lock', action: () => guardDecide(a.path, 'vpn') }, { label: 'Block', icon: 'block', danger: true, action: () => guardDecide(a.path, 'block') }]); });
onSeg($('guardFilter'), (v) => { rt.guardFilter = v; renderGuard(); });
$('guardSearch').addEventListener('input', renderGuard); $('guardLogSearch').addEventListener('input', renderGuardLog);
$('guardLogClear').onclick = async () => { await api('guardClear').catch(() => {}); renderGuardLog(); };
setInterval(() => { if (rt.page === 'firewall' && (rt.tab_firewall === 'ask' || rt.tab_firewall === 'log')) { if (rt.tab_firewall === 'log') renderGuardLog(); else if (!$('guardRules').matches(':focus-within')) guardLoad(); } }, 5000);
hostEvents.guard = () => guardLoad();
/** the engine needs the current proxy ports (for "VPN only" apps) */
function guardPorts() { api('guardSet', { ports: [S().socksPort, S().httpPort], tun: [V2Config.TUN_V4, V2Config.TUN_V6] }).then(guardLoad).catch(() => {}); }
ready.push(guardPorts);
