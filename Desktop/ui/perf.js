// Performance page: Windows Update, tweaks, power plan, startup programs, network repair. All of it can be undone.
'use strict';
rt.perf = null;
const PERF_GROUPS = [
  ['Games', ['gamemode', 'recording', 'gpu', 'mouse', 'throttle']],
  ['Internet', ['delivery', 'tcpack', 'store', 'drivers']],
  ['Quieter Windows', ['background', 'ads', 'websearch', 'widgets', 'telemetry', 'effects']],
];
const PERF_TEXT = {
  gamemode: ['pad', 'Game Mode', 'Windows gives a running game more of the processor and holds back updates'],
  recording: ['rec', 'Turn off background recording', 'Xbox Game Bar stops recording every game all the time. You can still record when you want'],
  gpu: ['chip', 'Let the graphics card schedule itself', 'A little less delay on newer cards. Turn it off again if a game stutters'],
  mouse: ['mouse', 'Raw mouse movement', 'Turns off “Enhance pointer precision”, so the same hand movement always moves the same distance'],
  throttle: ['bolt', 'No network limit while playing media', 'Windows holds back other network traffic while sound or video plays. This lifts that limit'],
  tcpack: ['send', 'Answer packets at once', 'Can lower the delay in some older TCP games, and costs a little download speed. Most games don’t need it'],
  delivery: ['up', 'Don’t upload Windows updates to strangers', 'Stops your PC from sending update files to other PCs on the internet'],
  store: ['box', 'Stop automatic Store updates', 'Apps from the Microsoft Store update only when you ask'],
  drivers: ['chip', 'Keep drivers out of Windows Update', 'Useful when Windows keeps replacing a graphics driver you installed yourself'],
  background: ['moon', 'No Store apps in the background', 'They stop refreshing while closed. Alarms and mail notifications may come late'],
  ads: ['ban', 'No tips and suggested apps', 'Removes suggestions from Start, the lock screen and Settings'],
  websearch: ['search', 'No web results in Start', 'Search in Start only looks on this PC, and answers faster'],
  widgets: ['window', 'Turn off widgets', 'The news and weather panel stops loading in the background'],
  telemetry: ['eye', 'Send less diagnostic data', 'Keeps only what Windows requires'],
  effects: ['brush', 'No transparency effects', 'Helps on weak graphics. Windows looks plainer'],
};
const AFTER = { signout: 'after signing out', restart: 'after a restart' };
const UPD_TEXT = {
  normal: 'Windows downloads and installs updates by itself. The safest choice.',
  notify: 'Windows tells you about updates and waits. Nothing downloads until you say so, which also keeps your ping steady.',
  pause: 'No updates until the date you choose, then everything goes back to normal by itself.',
  off: '<b>Security holes stay open while updates are off.</b> Antivirus definitions still update. Turn updates on once in a while, or use “Ask before downloading” instead.',
};
const REPAIRS = [
  ['dns', 'refresh', 'Clear the DNS memory', 'When a site moved or was filtered, and still doesn’t open', false],
  ['ip', 'route', 'Get a new local address', 'Asks your router again. The internet drops for a few seconds', true],
  ['adapter', 'plug', 'Restart the network card', 'Like pulling the cable and plugging it back in', true],
  ['winsock', 'wave', 'Reset Winsock', 'When apps can’t connect after removing an antivirus or VPN. Needs a restart', true],
  ['tcpip', 'gear', 'Reset TCP/IP', 'Puts Windows’ network settings back to how they were installed. Needs a restart', true],
];
async function perfLoad() { try { rt.perf = await api('perfGet'); } catch (e) { toast(e.message, 'err'); return; } renderPerf(); }
function renderPerf() {
  const p = rt.perf; if (!p) return;
  const items = Object.fromEntries(p.items.map((i) => [i.id, i])), usable = p.items.filter((i) => i.supported), good = usable.filter((i) => i.recommended), done = good.filter((i) => i.on).length, on = usable.filter((i) => i.on).length;
  countTo($('perfN'), on, (v) => String(Math.round(v)));
  $('perfRing').style.setProperty('--p', (usable.length ? on / usable.length : 0) * 251.3);
  $('perfTitle').textContent = done === good.length ? 'The recommended settings are on' : `${good.length - done} recommended ${good.length - done === 1 ? 'setting is' : 'settings are'} off`;
  $('perfText').textContent = 'The recommended ones have no side effects on any PC. The others depend on what you do with yours, so read their line first.';
  $('perfBest').disabled = done === good.length; $('perfUndo').disabled = !p.changed;
  // Windows Update
  const u = p.update; seg($('updMode'), rt.updPick || u.mode);
  $('updNote').innerHTML = (rt.updPick === 'pause' || (!rt.updPick && u.mode === 'pause') ? `<div style="display:flex;align-items:center;gap:12px;flex-wrap:wrap"><span class="grow">${u.mode === 'pause' && u.until ? `Paused until <b>${new Date(u.until).toLocaleDateString()}</b>. ` : ''}${UPD_TEXT.pause}</span><select class="inline-select" id="updDays">${[7, 14, 30, 60, 90, 180, 365].map((d) => `<option value="${d}"${d === 30 ? ' selected' : ''}>${d < 60 ? d + ' days' : d === 365 ? '1 year' : Math.round(d / 30) + ' months'}</option>`).join('')}</select><button class="btn filled small" id="updGoPause">Pause</button></div>` : UPD_TEXT[u.mode] || '')
    + (u.woke ? '<br><span class="mid">Windows turned its update service on again. V2Link turns it off the next time it starts.</span>' : '') + (!p.admin ? '<br>Changing this needs administrator rights.' : '');
  if ($('updGoPause')) $('updGoPause').onclick = () => updSet('pause', +$('updDays').value);
  // tweaks
  $('perfGroups').innerHTML = PERF_GROUPS.map(([name, ids]) => { const rows = ids.map((id) => items[id]).filter((i) => i && i.supported); return rows.length ? `<div class="section-label">${name}</div><div class="group">${rows.map((i) => { const [ic, t, s] = PERF_TEXT[i.id]; return `<label class="row"><span class="row-icon">${icon(ic)}</span><span class="row-main"><span class="row-title">${t}${i.recommended ? '<span class="badge on">recommended</span>' : ''}${i.after ? `<span class="badge">${AFTER[i.after]}</span>` : ''}</span><span class="row-sub">${s}</span></span><span class="switch"><input type="checkbox" data-tw="${i.id}" ${i.on ? 'checked' : ''}><i></i></span></label>`; }).join('')}</div>` : ''; }).join('');
  $$('[data-tw]').forEach((c) => c.addEventListener('change', async () => {
    const i = items[c.dataset.tw];
    if (i.admin && !rt.info.admin) { c.checked = !c.checked; await needAdmin(PERF_TEXT[i.id][1]); return; }
    try { rt.perf = await api('perfSet', { id: i.id, on: c.checked }); if (i.after) toast(`Takes effect ${AFTER[i.after]}`, 'ok'); } catch (e) { toast(e.message, 'err'); }
    renderPerf();
  }));
  // power
  $('powerList').innerHTML = (p.power || []).map((x) => `<button class="row server${x.active ? ' active' : ''}" data-pw="${esc(x.id)}"><span class="check">${icon('check')}</span><span class="row-main"><span class="row-title">${esc(x.name)}</span></span></button>`).join('') || '<div class="empty-row">Windows didn’t list any power plans.</div>';
  $$('[data-pw]').forEach((b) => { b.onclick = async () => { try { rt.perf.power = await api('powerSet', { id: b.dataset.pw }); } catch (e) { toast(e.message, 'err'); } renderPerf(); }; });
}
async function updSet(mode, days) {
  if (!(await needAdmin('Changing Windows Update'))) { rt.updPick = null; renderPerf(); return; }
  if (mode === 'off' && !(await confirmBox('Turn Windows Update off?', 'Windows stops fixing security holes on this PC until you turn it on again. New games and apps may also ask for updates you don’t have.\n\n“Ask before downloading” keeps updates from getting in your way without this risk.', { ok: 'Turn off', danger: true }))) { rt.updPick = null; renderPerf(); return; }
  try { rt.perf = await api('perfUpdate', { mode, days: days || 0 }); toast({ normal: 'Windows Update is automatic again', notify: 'Windows asks before downloading updates', pause: `Updates paused for ${days} days`, off: 'Windows Update is off' }[mode], 'ok'); } catch (e) { toast(e.message, 'err'); }
  rt.updPick = null; renderPerf();
}
async function startupLoad() {
  let list; try { list = await api('startupList'); } catch (e) { return; }
  $('startupBox').innerHTML = list.map((x) => `<label class="row">${appIcon(x.path, x.title)}<span class="row-main"><span class="row-title">${esc(x.title)}${x.missing ? '<span class="badge">file is gone</span>' : ''}</span><span class="row-sub one-line" title="${esc(x.cmd)}">${esc(x.path || x.cmd)}</span></span><span class="switch"><input type="checkbox" ${x.on ? 'checked' : ''} data-sc="${esc(x.scope)}" data-nm="${esc(x.name)}" data-ad="${x.admin ? 1 : ''}"><i></i></span></label>`).join('') || '<div class="empty-row">No programs start with Windows.</div>';
  $$('[data-sc]', $('startupBox')).forEach((c) => c.addEventListener('change', async () => {
    if (c.dataset.ad && !rt.info.admin) { c.checked = !c.checked; await needAdmin('Changing this program'); return; }
    try { await api('startupSet', { scope: c.dataset.sc, name: c.dataset.nm, on: c.checked }); } catch (e) { toast(e.message, 'err'); }
    startupLoad();
  }));
  const need = list.map((x) => x.path).filter((p) => p && !(p in rt.icons)); if (need.length) loadIcons(need).then(startupLoad);
}
onSeg($('updMode'), (v) => { if (v === 'pause') { rt.updPick = v; renderPerf(); } else updSet(v); });
$('perfBest').onclick = async () => { const admin = rt.info.admin; try { rt.perf = await api('perfRecommended'); toast(admin ? 'Recommended settings are on' : 'Done. The rest needs administrator rights', 'ok'); } catch (e) { toast(e.message, 'err'); } renderPerf(); };
$('perfUndo').onclick = async () => { if (!(await confirmBox('Undo everything?', 'Every setting V2Link changed on this page goes back to its earlier value, Windows Update too.', { ok: 'Undo' }))) return; try { rt.perf = await api('perfUndo'); toast('Everything is back to how it was', 'ok'); } catch (e) { toast(e.message, 'err'); } renderPerf(); };
$('repairList').innerHTML = REPAIRS.map(([id, ic, t, s]) => `<div class="row"><span class="row-icon">${icon(ic)}</span><span class="row-main"><span class="row-title">${t}</span><span class="row-sub">${s}</span></span><button class="btn tinted" data-fix="${id}">Run</button></div>`).join('');
$$('[data-fix]').forEach((b) => { b.onclick = async () => {
  const r = REPAIRS.find((x) => x[0] === b.dataset.fix);
  if (r[4] && !(await needAdmin(r[2]))) return;
  if (['winsock', 'tcpip'].includes(r[0]) && !(await confirmBox(r[2] + '?', 'Other VPN programs may need to be set up again afterwards. Windows has to restart to finish.', { ok: 'Reset', danger: true }))) return;
  b.disabled = true; b.textContent = 'Working…';
  try { await api('repair', { what: r[0] }); toast(['winsock', 'tcpip'].includes(r[0]) ? 'Done. Restart Windows to finish' : 'Done', 'ok'); } catch (e) { toast(e.message, 'err'); }
  b.disabled = false; b.textContent = 'Run';
}; });
pages.perf = { show: () => { renderPerf(); perfLoad(); startupLoad(); } };
