// Internet Boost page: several internet connections at once, what slows this PC down, weak internet mode, and tuning the VPN
// to the line. The measuring and the choosing happen in Links.cs and Road.cs; this decides what they should do and shows it.
'use strict';
const LINK_DEFAULT = { mode: 'backup', main: 'auto', share: -1, direct: false, pace: false, names: {}, speed: {} };
const LK = () => (state.links = { ...LINK_DEFAULT, ...(state.links || {}) });
rt.links = { links: [] }; rt.road = null; rt.lanes = {}; rt.linkMain = null;
const KIND = { cable: ['plug', 'Cable'], wifi: ['wifi', 'Wi-Fi'], phone: ['pad', 'Phone on USB'], hotspot: ['wifi', 'Phone hotspot'], bluetooth: ['wifi', 'Bluetooth'], mobile: ['wave', 'Mobile'] };
UiIcons.phone = '<rect x="7" y="3" width="10" height="18" rx="2.500"/><path d="M11 18h2"/>'; KIND.phone[0] = KIND.hotspot[0] = 'phone';
const linkName = (l) => LK().names[l.id] || (l.kind === 'wifi' && l.ssid ? l.ssid : l.kind === 'cable' ? 'Home cable' : KIND[l.kind] ? KIND[l.kind][1] : l.name);
const linkList = () => rt.links.links || [], mainFirst = () => { const m = linkMainId(); return linkList().slice().sort((a, b) => (b.id === m) - (a.id === m)); };
const linkById = (id) => linkList().find((l) => l.id === id);
const mbit = (v) => (v >= 100 ? Math.round(v) : v >= 10 ? v.toFixed(0) : v.toFixed(1));

// ---------- which one is the main one ----------
/** lower is better. A phone costs mobile data, so it has to be clearly better than the home line to become the main one */
const linkScore = (l) => (l.up === false ? 1e6 : l.ms == null ? 5000 : ({ phone: 60, hotspot: 60, mobile: 60, bluetooth: 150 }[l.kind] || 0) + l.ms + (l.loss || 0) * 12 + (l.refused || 0) * 12 + (l.jitter || 0) * 1.5 + (rt.lanes[l.id] && rt.lanes[l.id].rests ? 400 : 0));
/** the steadiest one, and it stays until another one is clearly better */
function linkMainId() {
  const list = linkList(), k = LK(); if (!list.length) return '';
  if (k.main !== 'auto' && linkById(k.main)) return k.main;
  const best = list.slice().sort((a, b) => linkScore(a) - linkScore(b))[0], now = linkById(rt.linkMain);
  if (!now || (now.n || 0) < 8 || (best.id !== now.id && linkScore(best) < linkScore(now) * .6 - 20)) rt.linkMain = best.id;
  return rt.linkMain;
}
/** Road carries V2Link's connections when there is something to choose, or when the ping should stay low */
/** once it carries connections it stays until the VPN is turned off: stopping it would end them all */
const roadWanted = () => linkList().length > 1 || LK().pace || (rt.connected && !!rt.road);
function roadPlan() { const k = LK(), speeds = {}; for (const l of linkList()) if (k.speed[l.id]) speeds[l.id] = k.speed[l.id]; return { on: roadWanted(), mode: linkList().length > 1 ? k.mode : 'main', main: linkMainId(), pace: k.pace, direct: k.direct, share: k.share, speeds }; }
const roadKey = (r) => (r && r.port ? `${r.port}:${linkList().length > 1 && LK().mode === 'both'}` : '');

async function linksLoad() { try { rt.links = await api('linksGet'); } catch (e) { return; } linksWatching(); api('linksMain', { id: linkMainId() }).catch(() => {}); }
/** connections are checked every few seconds only when it matters: there are two to choose from, the dialer is in use, or this page is open. One line alone needs no pings all day */
function linksWatching() { const want = (rt.page === 'boost' && !document.hidden) || !!rt.road || (linkList().length > 1 && LK().mode !== 'main'); if (want !== rt.watching) { rt.watching = want; api('linksWatch', { on: want, every: 5 }).catch(() => {}); } }
document.addEventListener('visibilitychange', linksWatching);
/** before the core starts: tell the dialer what to do, and put its port into the config */
async function linksPrepare() {
  await linksLoad();
  try { const r = await api('roadSet', roadPlan()); rt.road = r && r.port ? r : null; } catch (e) { rt.road = null; console.warn('road', e.message); }
  rt.roadKey = roadKey(rt.road); linksWatching();
}
function linkArgs() { if (!rt.road) return null; const m = linkById(linkMainId()); return { port: rt.road.port, pass: rt.road.pass, loop: rt.road.loop, both: linkList().length > 1 && LK().mode === 'both', card: m && linkList().length > 1 ? m.name : null }; }
/** settings changed or a cable was plugged in: most of it works at once, only turning the dialer on or off needs a reconnect */
async function linksApply() { await linksPrepareQuiet(); if (rt.connected && rt.runKey !== undefined && rt.roadKey !== rt.runKey) reconnectSoon(); renderBoostPage(); }
async function linksPrepareQuiet() { if (!rt.connected && !rt.road) { await linksLoad(); return; } await linksPrepare(); }
hostEvents.links = () => { const had = linkList().map((l) => l.id + l.up).join(); linksLoad().then(() => { const now = linkList().map((l) => l.id + l.up).join(); if (had !== now) { linkNews(had); linksApply(); renderBanners(); } else renderBoostPage(); }); };
function linkNews(had) {
  for (const l of linkList()) {
    if (had && !had.includes(l.id)) toast(`${linkName(l)} is connected${linkList().length > 1 && LK().mode !== 'main' ? (LK().mode === 'both' ? '. Downloads now use both' : '. It takes over if the other one stops') : ''}`, 'ok');
    else if (l.up === false && had.includes(l.id + 'true')) { const t = `${linkName(l)} stopped working${linkList().some((x) => x.up !== false) && LK().mode !== 'main' ? '. V2Link moved to the other connection' : ''}`; toast(t, 'err'); if (document.hidden) api('notify', { title: 'Internet connection', text: t }).catch(() => {}); }
  }
}

// ---------- drawing ----------
const pingWord = (l) => (l.up === false ? '<span class="bad">not working</span>' : l.ms == null ? 'measuring…' : `<span class="${l.ms + l.loss * 12 < 160 ? 'good' : l.ms + l.loss * 12 < 400 ? 'mid' : 'bad'}">${l.ms} ms</span>${l.refused > 8 ? `, <span class="bad">drops ${l.refused}% of new connections</span>` : l.loss ? `, ${l.loss}% lost` : ''}`);
function renderBoostPage() {
  boostBadge(); if (rt.page !== 'boost') return;
  const list = mainFirst(), k = LK(), two = list.length > 1, main = linkMainId(), M = rt.measuring || {};
  $('linkList').innerHTML = list.map((l) => {
    const sp = k.speed[l.id], lane = rt.lanes[l.id], m = M[l.id];
    return `<div class="row" data-link="${esc(l.id)}"><span class="row-icon${l.up !== false && (l.id === main || (k.mode === 'both' && two)) ? ' live' : ''}">${icon((KIND[l.kind] || KIND.cable)[0])}</span><span class="row-main"><span class="row-title">${esc(linkName(l))}${l.id === main && two ? '<span class="badge on">main</span>' : ''}${l.metered ? '<span class="badge">metered</span>' : ''}</span>
      <span class="row-sub">${pingWord(l)} · ${esc(l.name)}${l.signal >= 0 && l.kind !== 'cable' && l.kind !== 'phone' ? ` · signal ${l.signal}%` : ''}${lane && (lane.down > 2000 || lane.up > 2000) ? ` · now ↓ ${speed(lane.down)} ↑ ${speed(lane.up)}` : ''}</span></span>
      <span class="row-value num" style="line-height:1.35">${m ? `<span class="spin-dot" style="display:inline-block;margin-right:6px"></span>${m}` : sp ? `↓ <b>${mbit(sp.down)}</b> · ↑ <b>${mbit(sp.up)}</b> Mbit/s` : 'not measured'}</span><button class="mini" data-lm title="More">${icon('more')}</button></div>`;
  }).join('') + (list.length === 1 ? `<div class="row"><span class="row-icon">${icon('phone')}</span><span class="row-main"><span class="row-title">Add a second one</span><span class="row-sub">Plug your phone in with a USB cable and turn on “USB tethering” in its hotspot settings. It appears here by itself. Wi-Fi next to a cable works too.</span></span></div>` : list.length ? '' : '<div class="empty-row">No internet connection found. Plug in a cable or join a Wi-Fi.</div>');
  $$('[data-link]', $('linkList')).forEach((r) => { const l = linkById(r.dataset.link), open = (e) => { e.preventDefault(); linkMenu(l, e.clientX, e.clientY); }; $$('[data-lm]', r)[0].onclick = open; r.oncontextmenu = open; });
  // what both together give
  const sp = list.map((l) => ({ l, s: k.speed[l.id] })).filter((x) => x.s), sum = (d) => sp.reduce((a, x) => a + x.s[d], 0);
  $('linkGain').innerHTML = two && sp.length > 1 ? `<div class="note-card"><b>Together ${mbit(sum('down'))} Mbit/s down and ${mbit(sum('up'))} up</b><div class="gain">${sp.map((x, i) => `<i style="flex:${Math.max(.03, x.s.down / Math.max(.1, sum('down')))};background:${i ? 'var(--label-3)' : 'var(--accent)'}"></i>`).join('')}</div><div class="traffic-split" style="margin-top:7px">${sp.map((x, i) => `<span><i class="sw" style="background:${i ? 'var(--label-3)' : 'var(--accent)'}"></i> ${esc(linkName(x.l))} ${mbit(x.s.down)}</span>`).join('')}</div></div>` : '';
  $$('.mode-card', $('linkMode')).forEach((b) => { b.classList.toggle('active', two && b.dataset.v === k.mode); b.disabled = !two; b.style.opacity = two ? 1 : .5; });
  $('linkMain').innerHTML = `<option value="auto">Steadiest (now ${esc(list.length ? linkName(linkById(main) || list[0]) : '—')})</option>` + list.map((l) => `<option value="${esc(l.id)}">${esc(linkName(l))}</option>`).join(''); $('linkMain').value = linkById(k.main) ? k.main : 'auto';
  $('linkMain').closest('.row').classList.toggle('hidden', !two); $$('.link-both').forEach((r) => r.classList.toggle('hidden', !two || k.mode !== 'both'));
  const second = list.find((l) => l.id !== main), auto = k.share < 0, part = auto ? (sp.length > 1 && second ? Math.round((k.speed[second.id] || { down: 0 }).down / Math.max(.1, sum('down')) * 100) : 50) : Math.round(k.share * 100);
  if (document.activeElement !== $('linkShare')) $('linkShare').value = part; $('linkShare').style.setProperty('--v', $('linkShare').value + '%');
  if (second) $('linkShareSub').textContent = `${linkName(linkById(main))} ${100 - part}% · ${linkName(second)} ${part}%${auto ? (sp.length > 1 ? ', by their speed' : ', until you measure them') : ''}`;
  $('linkShareAuto').classList.toggle('hidden', auto); $('linkDirect').checked = k.direct; $('linkPace').checked = k.pace;
  const up = sp.slice().sort((a, b) => b.s.up - a.s.up)[0];
  $('linkNote').textContent = !two ? '' : k.mode === 'both' ? `Every new connection goes to the one with room left, and if it doesn’t answer within a moment, to the other one too. One single download still uses one connection; several at once add up.${up && up.l.id !== main ? ` ${linkName(up.l)} uploads faster, so with XHTTP servers uploads go there.` : ''}` : k.mode === 'backup' ? 'If the main one stops answering, V2Link uses the other one within seconds, without disconnecting the VPN.' : 'The other connection stays free for other programs.';
}
function boostBadge() { const b = $('navBoost'), two = linkList().length > 1; b.className = LK().weak && LK().weak.on ? 'hot' : two ? 'live' : ''; b.textContent = LK().weak && LK().weak.on ? 'weak' : two ? linkList().length : ''; }

function linkMenu(l, x, y) {
  const k = LK();
  showMenu(x, y, [
    { head: `${linkName(l)} · ${l.ip}` },
    { label: 'Make it the main one', icon: 'vpn', disabled: k.main === l.id || linkList().length < 2, action: () => linkSet({ main: l.id }) },
    { label: 'Rename', icon: 'more', action: () => { inputSheet('Name', [{ id: 'n', label: 'Name', placeholder: linkName(l) }], '', (v) => { k.names[l.id] = v.n.trim().slice(0, 30) || undefined; save(); renderBoostPage(); }); $('inSave').textContent = 'Save'; } },
    { label: 'Measure', icon: 'direct', action: () => measureLinks([l]) }, '-',
    { label: l.metered ? 'Not metered any more' : 'Treat as metered (saves data)', icon: 'more', action: async () => { if (!(await needAdmin('Changing this in Windows'))) return; try { rt.links = await api('linksMetered', { id: l.id, on: !l.metered }); toast(l.metered ? 'Windows uses it freely again' : 'Windows holds back updates and sync on it', 'ok'); } catch (e) { toast(e.message, 'err'); } renderBoostPage(); } },
    { label: 'Use it first in Windows too', icon: 'more', disabled: linkList().length < 2, action: async () => { if (!(await needAdmin('Changing the order of connections in Windows'))) return; try { rt.links = await api('linksPrefer', { id: l.id }); toast(`Programs outside V2Link use ${linkName(l)} first now`, 'ok'); } catch (e) { toast(e.message, 'err'); } renderBoostPage(); } },
    ...(rt.links.changed ? [{ label: 'Let Windows decide the order again', icon: 'more', action: async () => { if (await needAdmin('Changing this back')) api('linksPrefer', { id: '' }).then((r) => { rt.links = r; toast('Done', 'ok'); renderBoostPage(); }).catch((e) => toast(e.message, 'err')); } }] : []),
  ]);
}
function linkSet(patch) { Object.assign(LK(), patch); save(); linksApply(); }
/** both at once; how much each one carries is measured first if it isn't known yet */
function linkBoth() { linkSet({ mode: 'both' }); renderBanners(); const list = linkList().filter((l) => !LK().speed[l.id]); if (list.length) measureLinks(list); toast('Both connections work together now', 'ok'); }
const linkPair = () => linkList().map((l) => l.id).sort().join();
/** two connections, and one of them only waits: ask where people see it, once for this pair */
function linkBanner() {
  const list = linkList().filter((l) => l.up !== false), k = LK(); if (list.length < 2 || k.mode === 'both' || k.asked === linkPair()) return [];
  const names = mainFirst().slice(0, 2).map((l) => esc(linkName(l))), phone = list.some((l) => ['phone', 'hotspot', 'mobile', 'bluetooth'].includes(l.kind));
  return [`<div class="banner blue"><div class="banner-text"><b>${names[0]} and ${names[1]} are both connected</b><span>${k.mode === 'backup' ? 'The second one waits as a backup. ' : ''}Use them together for more speed?${phone ? ' Downloads then use mobile data too.' : ''}</span></div><button class="btn gray" id="linkNot">Not now</button><button class="btn filled" id="linkBoth">Use both</button></div>`];
}

// ---------- measuring ----------
hostEvents.linkSpeed = (d) => { if (rt.measuring && d.id in rt.measuring) { rt.measuring[d.id] = `${d.kind === 'up' ? '↑' : '↓'} ${mbit(d.mbps)}`; renderBoostPage(); } };
/** one after the other, so they don't disturb each other; a phone gets smaller tests */
async function measureLinks(which) {
  if (rt.measuring) return; await linksLoad();
  const list = which || linkList(); rt.measuring = {}; $('linkMeasure').disabled = true;
  for (const l of list) rt.measuring[l.id] = 'waiting'; renderBoostPage();
  for (const l of list) {
    const small = l.kind !== 'cable' && l.kind !== 'wifi', res = {};
    for (const [kind, limit] of [['down', small ? 8e6 : 2.5e7], ['up', small ? 3e6 : 8e6]]) {
      rt.measuring[l.id] = kind === 'up' ? '↑ …' : '↓ …'; renderBoostPage();
      try { res[kind] = await api('linksSpeed', { id: l.id, kind, seconds: 6, limit }); } catch (e) { res[kind] = { mbps: 0, error: e.message }; }
    }
    if (res.down.mbps || res.up.mbps) LK().speed[l.id] = { down: res.down.mbps, up: res.up.mbps, idle: res.down.idle ?? res.up.idle, busy: res.down.loaded, upBusy: res.up.loaded, upLost: res.up.loadedLoss, at: Date.now() };
    else toast(`${linkName(l)}: ${res.down.error || 'no answer'}`, 'err');
    delete rt.measuring[l.id]; renderBoostPage();
  }
  rt.measuring = null; $('linkMeasure').disabled = false; save(); linksApply();
}

// ---------- what is slowing me down? ----------
const diag = { rows: [], busy: false };
function diagAdd(sev, title, text, fix) { diag.rows.push({ sev, title, text, fix }); renderDiag(); }
function renderDiag(now) {
  const order = { bad: 0, mid: 1, good: 2 }, rows = diag.busy ? diag.rows : diag.rows.slice().sort((a, b) => order[a.sev] - order[b.sev]);
  $('diagList').innerHTML = rows.map((r) => `<div class="row"><span class="row-icon ${r.sev}">${icon(r.sev === 'good' ? 'check' : r.sev === 'mid' ? 'info' : 'x')}</span><span class="row-main"><span class="row-title">${esc(r.title)}</span><span class="row-sub">${esc(r.text)}</span></span>${r.fix ? `<button class="btn tinted small" data-fx="${diag.rows.indexOf(r)}">${esc(r.fix[0])}</button>` : ''}</div>`).join('') + (diag.busy ? `<div class="row plain"><span class="spin-dot"></span><span class="row-main"><span class="row-sub">${esc(now || diag.now || 'Checking…')}</span></span></div>` : '');
  if (now) diag.now = now;
  $$('[data-fx]', $('diagList')).forEach((b) => { b.onclick = async () => { b.disabled = true; try { await diag.rows[+b.dataset.fx].fix[1](); b.textContent = 'Done'; } catch (e) { toast(e.message, 'err'); b.disabled = false; } }; });
}
async function diagnose() {
  if (diag.busy) return; diag.busy = true; diag.rows = []; $('diagStart').disabled = true; renderDiag('Checking your connections…'); await linksLoad();
  const list = linkList(), k = LK(), main = linkMainId();
  if (!list.length) diagAdd('bad', 'No internet connection', 'Plug in a cable or join a Wi-Fi.');
  const qs = await Promise.all(list.map((l) => api('linksQuality', { id: l.id, count: 12 }).catch(() => null)));
  list.forEach((l, i) => {
    const q = qs[i], n = linkName(l); if (!q) return;
    if (q.router.ms == null || q.router.loss > 10 || q.router.ms > 25) diagAdd(q.router.ms == null ? 'mid' : 'bad', `${n}: the way to your ${l.kind === 'phone' || l.kind === 'hotspot' ? 'phone' : 'router'} is ${q.router.ms == null ? 'silent' : 'weak'}`, q.router.ms == null ? 'It doesn’t answer pings. That can be normal.' : `${q.router.ms} ms${q.router.loss ? `, ${q.router.loss}% lost` : ''} before the internet even begins.${l.kind === 'wifi' ? ' Move closer to the router, or use a cable.' : ' Try another cable or port.'}`);
    if (l.kind === 'wifi' && l.signal >= 0 && l.signal < 55) diagAdd('bad', `${n}: weak Wi-Fi signal (${l.signal}%)`, 'Move closer to the router, or use a cable.');
    if (q.net.ms == null) diagAdd('bad', `${n}: no internet`, 'The router answers, but nothing behind it does.');
    else if (q.net.loss > 8 || q.tcp.loss > 12) diagAdd('bad', `${n} loses connections`, `${q.net.loss}% of the pings and ${q.tcp.loss}% of new connections got no answer.${list.length > 1 ? '' : ' A second connection would hide this.'}`, list.length > 1 && k.mode === 'main' ? ['Use both', () => linkSet({ mode: 'both' })] : null);
    else diagAdd(q.net.ms > 250 ? 'mid' : 'good', `${n} answers in ${q.net.ms} ms`, q.net.ms > 250 ? 'That is a high ping before the VPN is even involved.' : 'Nothing gets lost.');
  });
  const stale = list.filter((l) => !k.speed[l.id] || Date.now() - k.speed[l.id].at > 20 * 60000);
  if (stale.length) { renderDiag('Measuring the speed of your connections…'); await measureLinks(stale); }
  for (const l of list) {
    const s = k.speed[l.id]; if (!s) continue; const n = linkName(l);
    if (s.up < 2.5 && (s.upLost > 15 || (s.upBusy || 0) > (s.idle || 100) + 300)) diagAdd('bad', `${n}: uploads block everything else`, `It uploads only ${mbit(s.up)} Mbit/s. While something uploads, the ping goes from ${s.idle ?? '?'} to ${s.upBusy ?? 'no answer'}${s.upBusy ? ' ms' : ''}${s.upLost ? ` and ${s.upLost}% gets lost` : ''}. V2Link can keep that queue short.`, k.pace ? null : ['Keep the ping low', () => paceSet(true)]);
    else if ((s.busy || 0) > (s.idle || 100) + 250) diagAdd('mid', `${n}: downloads raise the ping`, `From ${s.idle} to ${s.busy} ms while downloading.`, k.pace ? null : ['Keep the ping low', () => paceSet(true)]);
    if (s.down < 5) diagAdd('mid', `${n} is slow: ${mbit(s.down)} Mbit/s down`, 'This is the line itself. Weak internet mode keeps the rest of Windows off it.', LK().weak && LK().weak.on ? null : ['Weak internet mode', () => weakSet({ on: true })]);
  }
  if (list.length > 1 && k.mode !== 'both' && list.filter((l) => (k.speed[l.id] || {}).down > 2).length > 1) diagAdd('mid', 'Your second connection is idle', `Together they could give about ${mbit(list.reduce((a, l) => a + ((k.speed[l.id] || {}).down || 0), 0))} Mbit/s.`, ['Use both', () => linkSet({ mode: 'both' })]);
  if (list.length > 1 && rt.links.first && rt.links.first !== main) diagAdd('mid', `Windows uses ${linkName(linkById(rt.links.first))} first`, `${linkName(linkById(main))} is steadier right now. V2Link already uses that one; programs outside V2Link don’t.`, rt.info.admin ? ['Change the order', () => api('linksPrefer', { id: main })] : null);
  renderDiag('Checking DNS…');
  try { const cur = V2Common.dnsFind(S(), S().dnsRemote), r = await api('dnsTest', { servers: [{ id: 'sys', addr: 'system' }, { id: 'a', addr: '1.1.1.1' }, { id: 'b', addr: '8.8.8.8' }], domain: 'www.google.com', timeout: 3000 }); const t = r.sys && r.sys.ms; if (r.sys && r.sys.fake) diagAdd('mid', 'Your provider answers DNS with fake addresses', 'V2Link’s own DNS avoids that while connected.'); else if (t > 200) diagAdd('mid', `Looking up names is slow (${t} ms)`, 'Every new site waits for this first.', ['Open DNS', () => go('dns')]); else if (t) diagAdd('good', `Names are found in ${t} ms`, cur ? `While connected, V2Link asks ${cur.name}.` : ''); } catch (e) { /* not important */ }
  if (rt.connected) {
    renderDiag('Checking the VPN server…');
    try {
      const v = await api('speed', { kind: 'down', port: probePorts().vpn, seconds: 6 }), p = await api('speed', { kind: 'ping', port: probePorts().vpn, seconds: 4 }).catch(() => null), best = Math.max(0, ...list.map((l) => (k.speed[l.id] || {}).down || 0));
      if (best && v.mbps < best * .45) diagAdd('bad', `The VPN server gives ${mbit(v.mbps)} of your ${mbit(best)} Mbit/s`, 'Try another server, or let V2Link look for better settings.', ['Tune', () => tuneRun()]); else diagAdd('good', `The VPN keeps up: ${mbit(v.mbps)} Mbit/s`, p ? `Answers through it take ${p.ms} ms.` : '');
    } catch (e) { diagAdd('mid', 'The VPN server could not be measured', e.message); }
  } else diagAdd('mid', 'The VPN is off', 'Connect and check again to see what your server costs you.');
  renderDiag('Looking at this PC…');
  const card = main ? await api('cardGet', { id: main }).catch(() => null) : null;
  if (card && card.tuning >= 0 && card.tuning < 3) diagAdd('bad', 'Windows limits every download', 'Its receive window was switched off, probably by an “optimizer”. On a line with a high ping that costs most of the speed.', ['Repair', async () => { if (await needAdmin('Repairing this')) { await api('cardTuning'); } }]);
  const mtu = main ? await api('linksMtu', { id: main }).catch(() => null) : null;
  if (mtu && mtu.mtu < mtu.card) diagAdd('bad', `Packets are too large for this line (${mtu.card}, only ${mtu.mtu} fits)`, 'Some sites hang half-loaded because of this.', ['Repair', async () => { if (await needAdmin('Changing the packet size')) await api('linksMtuSet', { id: main, mtu: mtu.mtu }); }]);
  const live = ((await api('liveUse').catch(() => null)) || { rows: [] }).rows, eat = live.filter((x) => x.rate > 60000).slice(0, 3);
  if (eat.length) diagAdd('mid', `${eat.map((x) => x.name).join(', ')} ${eat.length === 1 ? 'is' : 'are'} busy right now`, `About ${speed(eat.reduce((a, x) => a + x.rate, 0))}. See below to hold them.`);
  diag.busy = false; $('diagStart').disabled = false; $('diagStart').textContent = 'Check again'; renderDiag();
}
function paceSet(on) { linkSet({ pace: on }); toast(on ? 'V2Link keeps the queue short from now on' : 'Full speed, whatever the ping does'); }

// ---------- weak internet mode ----------
const WEAK_DEFAULT = { on: false, pause: true, hold: true, ads: true, watch: true, apps: null };
const WK = () => (LK().weak = { ...WEAK_DEFAULT, ...(LK().weak || {}) });
const HOGS = /^(onedrive|googledrivefs|dropbox|icloudservices|icloudphotos|megasync|adobe.*update.*|creative cloud|ccxprocess|epicgameslauncher|epicwebhelper|battle\.net|eadesktop|galaxyclient|ubisoftconnect|upc|qbittorrent|utorrent|bittorrent|teams|ms-teams|phoneexperiencehost|yourphone)\.exe$/i;
/** apps on this PC that like to download in the background; the user can change the list */
function weakApps() { const w = WK(); if (w.apps) return w.apps; const seen = new Map(); for (const c of rt.conns) if (c.path && HOGS.test(c.path.split('\\').pop())) seen.set(c.path.toLowerCase(), c.path); return [...seen.values()]; }
async function weakApply(quiet) {
  const w = WK(), on = w.on, apps = on && w.hold ? weakApps() : [];
  if (on && w.ads && !S().adblock) { w.adsBefore = true; saveSettings({ adblock: true }); } else if ((!on || !w.ads) && w.adsBefore) { delete w.adsBefore; saveSettings({ adblock: false }); }
  let r = null; if (on || rt.weakWas) try { r = await api('weakSet', { pause: on && w.pause, hold: apps }); } catch (e) { if (!quiet) toast(e.message, 'err'); }
  rt.weakWas = on; rt.weakNow = r; save(); renderWeak(); boostBadge();
  if (on && !quiet && r && !r.admin && (w.pause || apps.length)) toast('Ads are blocked. Pausing Windows and apps needs administrator rights');
}
async function weakSet(patch) { Object.assign(WK(), patch); await weakApply(); }
function renderWeak() {
  const w = WK(), r = rt.weakNow, apps = weakApps();
  $('weakOn').checked = w.on; for (const [id, k] of [['weakPause', 'pause'], ['weakHold', 'hold'], ['weakAds', 'ads'], ['weakWatch', 'watch']]) $(id).checked = w[k];
  $$('[data-dep="weakOn"]').forEach((e) => e.classList.toggle('hidden', !w.on));
  $('weakSub').textContent = !w.on ? 'Keeps everything unimportant off your line, so what you use gets all of it' : [w.pause && r && r.admin ? 'Windows downloads wait' : '', w.hold && r && r.admin && apps.length ? `${apps.length} ${apps.length === 1 ? 'app is' : 'apps are'} offline` : '', w.ads ? 'ads are blocked' : ''].filter(Boolean).join(', ') || 'On';
  $('weakHoldSub').innerHTML = `${apps.length ? esc(apps.map((p) => p.split('\\').pop().replace(/\.exe$/i, '')).join(', ')) : 'No such app is online'} · <button class="link-btn" id="weakPick">choose</button>`;
  $('weakPick').onclick = (e) => { e.preventDefault(); weakPick(e.clientX, e.clientY); };
}
function weakPick(x, y) {
  const now = weakApps();
  showMenu(x, y, [{ head: 'Apps that stay offline' }, ...now.map((p) => ({ label: 'Remove ' + p.split('\\').pop(), icon: 'kill', action: () => weakSet({ apps: now.filter((z) => z !== p) }) })), ...(now.length ? ['-'] : []), { label: 'Add an app…', icon: 'more', action: () => pickApp('Hold this app', (a) => weakSet({ apps: [...new Set([...now, a.path])] })) }]);
}
for (const [id, k] of [['weakOn', 'on'], ['weakPause', 'pause'], ['weakHold', 'hold'], ['weakAds', 'ads'], ['weakWatch', 'watch']]) $(id).addEventListener('change', (e) => weakSet({ [k]: e.target.checked }));

// ---------- tune the VPN for this line ----------
const TUNES = [
  { id: 'now', name: 'As it is now', set: {} },
  { id: 'plain', name: 'A connection for every request', set: { mux: false } },
  { id: 'mux8', name: 'One shared connection', set: { mux: true, muxConcurrency: 8 } },
  { id: 'mux3', name: 'A few shared connections', set: { mux: true, muxConcurrency: 3 } },
];
async function tuneRun() {
  if (rt.tuning || (rt.bench && rt.bench.running)) return;
  let p = activeProfile(); if (!p || p.none) { toast('Choose a server first'); return; }
  if (p.auto) p = p.pool.find((x) => rt.autoNow && x.name === rt.autoNow.name) || p.pool[0];
  if (p.outbound.streamSettings && p.outbound.streamSettings.network === 'xhttp' || !V2Config.muxEligible(p.outbound)) { $('tuneList').innerHTML = `<div class="empty-row">“${esc(p.name)}” already manages its own shared connections, so there is nothing to choose here. The other parts of this page still help.</div>`; return; }
  rt.tuning = true; $('tuneStart').disabled = true; go('boost'); const s = S(), list = TUNES.filter((t, i) => !i || Object.entries(t.set).some(([k, v]) => s[k] !== v && !(k === 'muxConcurrency' && !t.set.mux))), res = {};
  const draw = (now) => { $('tuneList').innerHTML = list.map((t) => { const r = res[t.id]; return `<div class="row bench-row${r && r.best ? ' best' : ''}"><span class="row-main"><span class="row-title">${t.name}${r && r.best ? '<span class="badge on">fastest</span>' : ''}</span><span class="row-sub">${r ? (r.error ? esc(r.error) : `12 requests at once in ${r.page} ms`) : now === t.id ? 'Measuring…' : 'Waiting'}</span></span><span class="row-value num">${r && !r.error ? mbit(r.mbps) + ' Mbit/s' : now === t.id ? '<span class="spin-dot" style="display:inline-block"></span>' : ''}</span></div>`; }).join(''); };
  try {
    draw(); await resolveServerHosts(p); await fetchPins(p);
    const b = V2Config.buildTuneConfig(state, p, list.map((t) => t.set), 10890, { hostIps: rt.hostIps || {}, pins: rt.pins || {}, links: linkArgs() });
    await api('benchStart', { config: JSON.stringify(b.config), waitPort: b.ports[b.ports.length - 1].http });
    for (let i = 0; i < list.length; i++) {
      draw(list[i].id); const port = b.ports[i].http;
      try {
        const pages = []; for (let n = 0; n < 2; n++) { const t0 = performance.now(), r = await Promise.all(Array.from({ length: 12 }, (_, q) => api('probe', { url: `https://${['www.gstatic.com/generate_204', 'cp.cloudflare.com/generate_204', 'www.google.com/generate_204'][q % 3]}`, port, timeout: 9000 }).catch(() => null))); if (r.filter((x) => x && x.ok).length >= 9) pages.push(performance.now() - t0); }
        if (!pages.length) throw new Error('This server does not answer this way');
        const d = await api('speed', { kind: 'down', port, seconds: 5 }); res[list[i].id] = { page: Math.round(Math.min(...pages)), mbps: d.mbps };
      } catch (e) { res[list[i].id] = { error: String(e.message).slice(0, 90) }; }
      draw(list[i + 1] && list[i + 1].id);
    }
    const good = list.filter((t) => res[t.id] && !res[t.id].error), top = Math.max(.1, ...good.map((t) => res[t.id].mbps)), quick = Math.min(...good.map((t) => res[t.id].page)), score = (t) => res[t.id].mbps / top + quick / res[t.id].page;
    if (!good.length) throw new Error('The server did not answer. Try again when the line is calmer.');
    let best = good.sort((a, b2) => score(b2) - score(a))[0];
    // lines go up and down by themselves: the winner has to beat today's setting a second time, one right after the other
    if (best.id !== 'now' && res.now && !res.now.error) {
      for (const t of [best, list[0]]) { draw(t.id); try { const d = await api('speed', { kind: 'down', port: b.ports[list.indexOf(t)].http, seconds: 5 }); res[t.id].mbps = Math.round((res[t.id].mbps + d.mbps) / 2 * 10) / 10; } catch (e) { if (t !== list[0]) res[t.id].mbps /= 2; } }
      if (score(best) <= score(list[0]) * 1.12) best = list[0];
    }
    const now = res.now && !res.now.error ? score(list[0]) : 0;
    res[best.id].best = true; draw();
    if (best.id !== 'now' && score(best) > now * 1.08) { p.noMux = false; saveSettings(best.set); toast(`Now using: ${best.name.toLowerCase()}`, 'ok'); } else { if (best.id !== 'now') { delete res[best.id].best; res.now.best = true; draw(); } toast('Your settings are already the best for this line', 'ok'); }
  } catch (e) { $('tuneList').innerHTML = `<div class="empty-row">${esc(e.message)}</div>`; }
  api('benchStop').catch(() => {}); rt.tuning = false; $('tuneStart').disabled = false; $('tuneStart').textContent = 'Test again';
}

// ---------- who uses it now ----------
async function liveLoad() { if (rt.page !== 'boost' || document.hidden) return; const r = await api('liveUse').catch(() => null); if (r) { rt.using = r; liveShow(); } }
function liveShow() {
  const r = rt.using; if (!r) return; const list = r.rows.slice(0, 7), top = Math.max(20000, ...list.map((x) => x.rate)), held = new Set(WK().on && WK().hold ? weakApps().map((p) => p.toLowerCase()) : []); loadIcons(list.map((x) => x.path));
  calmList($('liveList'), list, (x) => programKey(x.path), (x) => `<div class="row use-row" data-path="${esc(x.path)}">${appIcon(x.path, x.name)}<span class="row-main"><span class="row-title">${esc(x.name)}</span><span class="bar"><i style="width:${(r.exact ? x.down / top * 100 : Math.max(2, x.rate / top * 100)).toFixed(1)}%"></i><i style="width:${(r.exact ? x.up / top * 100 : 0).toFixed(1)}%"></i></span></span><span class="row-value num">${r.exact ? `↓ ${speed(x.down)}<br>↑ ${speed(x.up)}` : speed(x.rate)}</span><button class="btn gray small" data-hold ${isFixed(x.path) || held.has(x.path.toLowerCase()) ? 'disabled' : ''}>${held.has(x.path.toLowerCase()) ? 'waits' : 'Pause 1 h'}</button></div>`, { empty: '<div class="empty-row">Nothing uses much right now.</div>' });
  $('liveNote').textContent = r.exact ? 'download and upload' : 'about, download and upload together';
}
$('liveList').onclick = async (e) => { const b = e.target.closest('[data-hold]'); if (b && (await needAdmin('Keeping an app offline'))) guardDecide(b.closest('[data-path]').dataset.path.split('|')[0], 'block', 60); };
async function roadLoad() { if (!rt.road) { rt.lanes = {}; return; } const r = await api('roadGet').catch(() => null); if (r) { rt.lanes = Object.fromEntries((r.lanes || []).map((l) => [l.id, l])); } }

// ---------- network card ----------
async function nicLoad() {
  const id = linkMainId(), l = linkById(id); if (!l) { $('nicList').innerHTML = '<div class="empty-row">No network card in use.</div>'; return; }
  const c = await api('cardGet', { id }).catch(() => null); if (!c) return;
  const slow = c.tuning >= 0 && c.tuning < 3;
  $('nicList').innerHTML = `<div class="row"><span class="row-icon">${icon('down')}</span><span class="row-main"><span class="row-title">Receive window</span><span class="row-sub">${slow ? 'Switched off. This limits every download on a line with a high ping' : 'Grows with the line, as it should'}</span></span>${slow ? '<button class="btn filled small" id="nicTune">Repair</button>' : '<span class="badge on">good</span>'}</div>`
    + (c.can ? `<div class="row"><span class="row-icon">${icon('bolt')}</span><span class="row-main"><span class="row-title">Power saving of the network card</span><span class="row-sub">${c.saving ? `${c.saving} power-saving ${c.saving === 1 ? 'option is' : 'options are'} on. They can add small delays; turning them off restarts the card for a few seconds` : c.changed ? 'Turned off by V2Link' : 'Off'}</span></span>${c.saving ? '<button class="btn tinted small" id="nicPower">Turn off</button>' : c.changed ? '<button class="btn gray small" id="nicPower">Undo</button>' : '<span class="badge on">good</span>'}</div>` : '')
    + `<div class="row"><span class="row-icon">${icon('plug')}</span><span class="row-main"><span class="row-title">${l.kind === 'cable' ? 'Cable speed' : 'Link speed'}: ${l.rate >= 1e9 ? l.rate / 1e9 + ' Gbit/s' : Math.round(l.rate / 1e6) + ' Mbit/s'}</span><span class="row-sub">${l.kind === 'cable' && l.rate <= 1e8 ? 'The cable or the router port only does 100 Mbit/s. That matters only if your internet is faster than that' : 'What the card and the other side agreed on'}</span></span></div>`;
  if ($('nicTune')) $('nicTune').onclick = async () => { if (!(await needAdmin('Repairing this'))) return; try { await api('cardTuning'); toast('Repaired', 'ok'); } catch (e) { toast(e.message, 'err'); } nicLoad(); };
  if ($('nicPower')) $('nicPower').onclick = async () => { if (!(await needAdmin('Changing the network card'))) return; $('nicPower').disabled = true; try { await api('cardPower', { id, full: !!c.saving }); toast('Done. The card is starting again', 'ok'); } catch (e) { toast(e.message, 'err'); } setTimeout(nicLoad, 5000); };
}

$$('.mode-card', $('linkMode')).forEach((b) => { b.onclick = () => { if (b.dataset.v === 'both') linkBoth(); else linkSet({ mode: b.dataset.v }); }; });
$('linkMain').addEventListener('change', (e) => linkSet({ main: e.target.value })); $('linkDirect').addEventListener('change', (e) => linkSet({ direct: e.target.checked })); $('linkPace').addEventListener('change', (e) => paceSet(e.target.checked));
$('linkShare').addEventListener('input', (e) => { e.target.style.setProperty('--v', e.target.value + '%'); LK().share = Math.max(.02, Math.min(.98, e.target.value / 100)); renderBoostPage(); }); $('linkShare').addEventListener('change', (e) => { e.target.blur(); linkSet({}); }); $('linkShareAuto').onclick = () => linkSet({ share: -1 });
$('linkMeasure').onclick = () => measureLinks(); $('diagStart').onclick = diagnose; $('tuneStart').onclick = tuneRun;
pages.boost = { show: () => { renderBoostPage(); renderWeak(); linksLoad().then(renderBoostPage); nicLoad(); liveLoad(); if (!rt.conns.length) refreshConns(true).then(renderWeak); }, hide: () => linksWatching() };
setInterval(async () => { if (rt.page === 'boost' && !document.hidden && !rt.measuring) { await Promise.all([linksLoad(), roadLoad()]); renderBoostPage(); } }, 2500);
setInterval(liveLoad, 2000);
ready.push(() => { linksLoad().then(() => { renderBoostPage(); boostBadge(); renderBanners(); }); if (WK().on) setTimeout(() => weakApply(true), 6000); });
