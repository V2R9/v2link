// Games page: the library, what happens while a game runs, the way games go online, and the ping to game regions.
'use strict';
rt.games = { list: [], art: {}, playing: [], boost: null, scanned: 0 };
const BOOST_DEFAULT = { on: true, power: true, priority: true, services: true };
const boostCfg = () => ({ ...BOOST_DEFAULT, ...(state.boost || {}) });
const gameCfg = (id) => (state.games && state.games.cfg && state.games.cfg[id]) || {};
const gameRule = (g) => (g.exe ? (S().rules || []).find((r) => r.type === 'app' && r.enabled !== false && r.value.toLowerCase() === g.exe.split('\\').pop().toLowerCase()) : null);
const ROUTE_NAME = { proxy: 'VPN', direct: 'Direct' };

async function gamesScan(again) {
  const extra = ((state.games && state.games.extra) || []).map((x) => ({ name: x.name, exe: x.exe }));
  if (again) $('gamesRefresh').classList.add('spin');
  try { rt.games.list = await api('gamesScan', { extra }); rt.games.scanned = Date.now(); } catch (e) { if (again) toast(e.message, 'err'); }
  $('gamesRefresh').classList.remove('spin');
  renderGames();
  const need = rt.games.list.map((g) => g.id).filter((id) => !(id in rt.games.art));
  for (let i = 0; i < need.length; i += 12) { // pictures arrive in small batches, so the page never waits for all of them
    const part = need.slice(i, i + 12); part.forEach((id) => { rt.games.art[id] = null; });
    Object.assign(rt.games.art, await api('gamesArt', { ids: part }).catch(() => ({})));
    renderGames();
  }
}
const gameHidden = (g) => !!gameCfg(g.id).hidden;
function setGameCfg(id, patch) { state.games = { extra: [], cfg: {}, ...(state.games || {}) }; state.games.cfg[id] = { ...gameCfg(id), ...patch }; save(); }

function gamePic(g) { const a = rt.games.art[g.id]; return a ? `<img src="${a}" alt="" class="${g.cover ? '' : 'icon'}">` : `<span style="font:600 34px var(--font-d);color:var(--label-3)">${esc(g.name[0] || '?')}</span>`; }
function renderGames() {
  if (rt.page !== 'games') { gamesBadge(); return; }
  const G = rt.games, live = new Set(G.playing.map((p) => p.id)), last = (g) => gameCfg(g.id).last || 0;
  const list = G.list.filter((g) => rt.showHidden || !gameHidden(g)).sort((a, b) => (live.has(b.id) - live.has(a.id)) || last(b) - last(a) || a.name.localeCompare(b.name)), hidden = G.list.filter(gameHidden).length;
  $('gamesSub').innerHTML = G.scanned ? `${G.list.length} ${G.list.length === 1 ? 'game' : 'games'} on this PC${hidden ? ` · <button class="link-btn" id="gamesHidden">${rt.showHidden ? 'hide' : 'show'} ${hidden} hidden</button>` : ''}` : 'Looking for games…';
  if ($('gamesHidden')) $('gamesHidden').onclick = () => { rt.showHidden = !rt.showHidden; renderGames(); };
  const html = list.map((g) => {
    const r = gameRule(g);
    return `<div class="game${live.has(g.id) ? ' on' : ''}" data-id="${esc(g.id)}"><div class="art">${gamePic(g)}${live.has(g.id) ? '<span class="on-air">Playing</span>' : ''}<div class="play"><button class="btn" data-play>${icon('play')}Play</button><button class="mini" data-menu title="Options">${icon('more')}</button></div></div>
      <span class="name" title="${esc(g.name)}">${esc(g.name)}</span><span class="meta">${esc(g.store === 'own' ? 'Added by you' : g.store)}${r ? ` · ${ROUTE_NAME[r.action] || 'Blocked'}` : ''}${gameCfg(g.id).boost === false ? ' · no boost' : ''}</span></div>`;
  }).join('') || (G.scanned ? `<div class="empty" style="grid-column:1/-1">${icon('pad')}<b>No games found</b>V2Link looks for Steam, Epic, Riot, Ubisoft, GOG, Xbox, Battle.net, EA and Rockstar games. Add any other game yourself.</div>` : '');
  if (html !== G.html) {
    G.html = html; $('gameGrid').innerHTML = html;
    $$('.game', $('gameGrid')).forEach((c) => {
      const g = G.list.find((x) => x.id === c.dataset.id), menu = (e) => { e.preventDefault(); e.stopPropagation(); gameMenu(g, e.clientX, e.clientY); };
      c.querySelector('[data-play]').onclick = () => playGame(g); c.querySelector('[data-menu]').onclick = menu; c.oncontextmenu = menu; c.ondblclick = () => playGame(g);
    });
  }
  renderNow(); renderBoost(); gamesBadge();
}
function gamesBadge() { const n = rt.games.playing.length, b = $('navGames'); b.className = n ? 'live' : ''; b.textContent = n ? 'on' : rt.games.list.length || ''; }
async function playGame(g) {
  setGameCfg(g.id, { last: Date.now() });
  try { await api('gameStart', { id: g.id }); toast(`Starting ${g.name}…`, 'ok'); } catch (e) { toast(e.message, 'err'); }
}
function gameMenu(g, x, y) {
  const r = gameRule(g), exe = g.exe ? g.exe.split('\\').pop() : '', way = (action) => () => {
    if (!exe) { toast('V2Link does not know this game’s program yet. Start it once.', 'err'); return; }
    const rules = S().rules.filter((z) => !(z.type === 'app' && z.value.toLowerCase() === exe.toLowerCase()));
    if (action) rules.push(normalizeRule({ type: 'app', value: exe, path: g.exe, action }));
    saveSettings({ rules }); renderGames();
    toast(action ? `${g.name} ${action === 'proxy' ? 'uses the VPN' : 'connects directly'}${S().mode !== 'tun' ? '. Games follow this in Whole PC mode' : ''}` : `${g.name} follows the general rule`, 'ok');
  };
  showMenu(x, y, [
    { head: g.name },
    { label: 'Play', icon: 'vpn', action: () => playGame(g) }, '-',
    { label: 'Go online through the VPN', icon: 'vpn', disabled: r && r.action === 'proxy', action: way('proxy') },
    { label: 'Go online directly', icon: 'direct', disabled: r && r.action === 'direct', action: way('direct') },
    ...(r ? [{ label: 'Follow the general rule', icon: 'more', action: way(null) }] : []), '-',
    { label: gameCfg(g.id).boost === false ? 'Use Game Boost' : 'Don’t boost this game', icon: 'more', action: () => { setGameCfg(g.id, { boost: gameCfg(g.id).boost === false }); boostSend(); renderGames(); } },
    { label: 'Fix “can’t join” problems', icon: 'unlock', disabled: !g.exe, action: () => gameFirewall(g) },
    { label: 'Open the folder', icon: 'folder', action: () => api('reveal', { path: g.exe || g.dir }).catch(() => {}) },
    ...(g.store === 'own' ? [{ label: 'Remove from the list', icon: 'kill', danger: true, action: () => { state.games.extra = state.games.extra.filter((z) => z.exe !== g.exe); save(); gamesScan(); } }] : [{ label: gameHidden(g) ? 'Show again' : 'Hide', icon: 'kill', action: () => { setGameCfg(g.id, { hidden: !gameHidden(g) }); renderGames(); } }]),
  ]);
}
/** Windows adds block rules when someone clicks "Cancel" on its firewall question; then friends can't join and hosting fails */
async function gameFirewall(g) {
  if (!(await needAdmin('Changing Windows Firewall for a game'))) return;
  try { const r = await api('gameFirewall', { exe: g.exe, name: g.name }); toast(r.removed ? `Windows was blocking ${g.name}. It is allowed now` : `${g.name} is allowed in Windows Firewall`, 'ok'); } catch (e) { toast(e.message, 'err'); }
}

function renderNow() {
  const G = rt.games, p = G.playing[0], box = $('gameNow');
  if (!p) { box.innerHTML = ''; return; }
  const g = G.list.find((x) => x.id === p.id) || { id: p.id, name: p.name }, b = G.boost || {}, r = gameRule(g);
  const facts = [b.active ? 'Boost is on' : boostCfg().on ? 'Boost is off for this game' : 'Boost is off', ...(b.plan ? ['fastest power plan'] : []), ...((b.paused || []).length ? [`${b.paused.length} Windows services paused`] : []), r ? (r.action === 'proxy' ? 'online through the VPN' : r.action === 'direct' ? 'online directly' : 'blocked') : rt.connected && S().mode === 'tun' ? 'online through the VPN' : 'online directly'];
  box.innerHTML = `<div class="group now" style="margin-bottom:18px">${G.art[g.id] ? `<img src="${G.art[g.id]}" class="${g.cover ? '' : 'icon'}" alt="">` : ''}<div class="grow"><small class="muted">Playing now</small><br><b>${esc(g.name)}</b><div class="muted" style="margin-top:3px">${esc(facts.join(' · '))}</div></div></div>`;
}
function renderBoost() {
  const c = boostCfg();
  $('boostOn').checked = c.on; $('boostPower').checked = c.power; $('boostPriority').checked = c.priority; $('boostServices').checked = c.services;
  $$('[data-dep="boostOn"]').forEach((e) => e.classList.toggle('hidden', !c.on));
}
function boostSend() { const c = boostCfg(), off = Object.entries((state.games && state.games.cfg) || {}).filter(([, v]) => v.boost === false).map(([id]) => id); return api('boostSet', { ...c, except: off }).then((b) => { rt.games.boost = b; }).catch(() => {}); }
for (const [id, k] of [['boostOn', 'on'], ['boostPower', 'power'], ['boostPriority', 'priority'], ['boostServices', 'services']]) $(id).addEventListener('change', (e) => { state.boost = { ...boostCfg(), [k]: e.target.checked }; save(); boostSend().then(renderGames); });

async function onGame(d) { // a game started or ended
  rt.games.playing = await api('gamesPlaying').catch(() => []); rt.games.boost = await api('boostGet').catch(() => null);
  FX.game = rt.games.playing.length > 0 && S().motion !== 'full';
  if (d && d.on && d.id) setGameCfg(d.id, { last: Date.now() });
  renderGames();
}

// ---------- ping to game regions ----------
const REGIONS = [
  ['eu-central-1', 'Frankfurt', 'DE'], ['eu-west-1', 'Dublin', 'IE'], ['eu-west-2', 'London', 'GB'], ['eu-west-3', 'Paris', 'FR'], ['eu-north-1', 'Stockholm', 'SE'], ['eu-south-1', 'Milan', 'IT'], ['il-central-1', 'Tel Aviv', 'IL'], ['me-south-1', 'Bahrain', 'BH'],
  ['ap-south-1', 'Mumbai', 'IN'], ['ap-southeast-1', 'Singapore', 'SG'], ['ap-southeast-3', 'Jakarta', 'ID'], ['ap-east-1', 'Hong Kong', 'HK'], ['ap-northeast-1', 'Tokyo', 'JP'], ['ap-northeast-2', 'Seoul', 'KR'], ['ap-northeast-3', 'Osaka', 'JP'], ['ap-southeast-2', 'Sydney', 'AU'],
  ['us-east-1', 'Virginia', 'US'], ['us-east-2', 'Ohio', 'US'], ['us-west-1', 'California', 'US'], ['us-west-2', 'Oregon', 'US'], ['ca-central-1', 'Montreal', 'CA'], ['sa-east-1', 'São Paulo', 'BR'], ['af-south-1', 'Cape Town', 'ZA'], ['mx-central-1', 'Mexico', 'MX'],
];
async function regionTest() {
  if (rt.regionBusy) return;
  rt.regionBusy = true; $('regionStart').disabled = true; $('regionStart').textContent = 'Testing…';
  const ids = REGIONS.map((r) => r[0]), vpn = rt.connected ? Number(S().probePort || 10816) + 2 : 0, R = (rt.regions = { direct: {}, vpn: vpn ? {} : null, at: Date.now() });
  for (let i = 0; i < ids.length; i += 8) {
    const part = ids.slice(i, i + 8);
    const [a, b] = await Promise.all([api('regionPing', { regions: part, port: 0, count: 6 }).catch(() => ({})), vpn ? api('regionPing', { regions: part, port: vpn, count: 6 }).catch(() => ({})) : null]);
    Object.assign(R.direct, a); if (b) Object.assign(R.vpn, b);
    renderRegions();
  }
  rt.regionBusy = false; $('regionStart').disabled = false; $('regionStart').textContent = 'Test again';
  renderRegions(true);
}
function renderRegions(done) {
  const R = rt.regions; if (!R) return;
  const best = (id) => Math.min(...[R.direct[id], R.vpn && R.vpn[id]].filter(Boolean).map((x) => x.ms), 9999), rows = REGIONS.filter(([id]) => id in R.direct || (done && best(id) < 9999)).sort((a, b) => best(a[0]) - best(b[0])), top = Math.max(150, ...rows.map(([id]) => Math.max((R.direct[id] || {}).ms || 0, (R.vpn && (R.vpn[id] || {}).ms) || 0)));
  const cell = (x) => (x ? `<div><span class="num">${x.ms} ms</span>${x.loss ? ` <span class="${x.loss > 5 ? 'bad' : 'mid'}">${x.loss}% lost</span>` : ''}<div class="track" style="--c:${x.ms < 80 ? 'var(--green)' : x.ms < 160 ? 'var(--orange)' : 'var(--red)'}"><i style="width:${Math.min(100, x.ms / top * 100)}%"></i></div></div>` : '<span class="muted">no answer</span>');
  $('regionList').innerHTML = `<div class="region head"><span></span><span>City</span><span>Without the VPN</span><span>${R.vpn ? 'Through the VPN' : 'Connect to compare'}</span><span>Better</span></div>` + rows.map(([id, city, cc]) => {
    const a = R.direct[id], b = R.vpn && R.vpn[id], score = (x) => x.ms + x.loss * 8, win = a && b ? (Math.abs(score(a) - score(b)) < 8 ? 'Same' : score(a) < score(b) ? 'Direct' : 'VPN') : a ? 'Direct' : b ? 'VPN' : '—';
    return `<div class="region">${ccBadge(cc)}<span>${city}</span>${cell(a)}${R.vpn ? cell(b) : '<span></span>'}<b>${win}</b></div>`;
  }).join('');
}
$('regionStart').onclick = regionTest;

$('gamesRefresh').onclick = () => gamesScan(true);
$('gameAdd').onclick = async () => {
  const f = await api('pickFile', { filter: 'Programs|*.exe', text: false }); if (!f) return;
  state.games = { extra: [], cfg: {}, ...(state.games || {}) };
  if (!state.games.extra.some((x) => x.exe.toLowerCase() === f.path.toLowerCase())) state.games.extra.push({ name: f.name.replace(/\.exe$/i, ''), exe: f.path });
  save(); gamesScan(true);
};
pages.games = { show: () => { rt.games.html = null; renderGames(); renderSettings(); if (Date.now() - rt.games.scanned > 60000) gamesScan(); onGame(); } };
hostEvents.game = onGame; hostEvents.boost = () => onGame();
// Boost has to know its settings before the first game runs
ready.push(() => { boostSend(); setTimeout(() => gamesScan(), 4000); });
