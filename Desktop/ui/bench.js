// V2Link Desktop — server tests: every server at the same time (ping, download, upload, calls), and Auto picking by
// speed or voice, re-checked on a timer and switched without reconnecting.
// Loaded after features.js; shares app.js's helpers and state.
'use strict';

const BENCH_BASE = 10840; // the first test port; every server gets one
const BENCH_PART = 60;    // servers per test engine; longer lists run in parts
rt.bench = { running: false, busy: new Map(), live: {}, part: 0, step: '', line: {} };

// lower is better for ping and voice, higher for speeds
const BENCH = {
  ping: { score: (r) => (r.ping ? r.ping.avg ?? r.ping.ms : null), high: false },
  down: { score: (r) => (r.down ? r.down.mbps : null), high: true },
  up: { score: (r) => (r.up ? r.up.mbps : null), high: true },
  // voice: what you hear is the round trip plus how much it wobbles, and lost packets hurt most
  voice: { score: (r) => (r.voice ? r.voice.ms + 2 * r.voice.jitter + 15 * r.voice.loss : null), high: false },
};
const benchVal = (r, k) => (r ? BENCH[k].score(r) : null);

function benchBest(list, res, by) {
  const m = BENCH[by], exact = list.some((p) => res[p.id] && res[p.id].final); // the finalists were measured alone: only their speeds are comparable
  const scored = list.filter((p) => !m.high || !exact || res[p.id]?.final).map((p) => ({ p, v: benchVal(res[p.id], by) })).filter((x) => x.v != null && !(m.high && x.v <= 0));
  if (!scored.length) return null;
  scored.sort((a, b) => (m.high ? b.v - a.v : a.v - b.v));
  return scored[0].p;
}

/** a speed to rank by: exact if it was measured alone. In a crowd nobody gets more than a share, so there it only shows who is slower than the rest */
function benchGuess(list, res, k) {
  const alone = [], shared = []; for (const p of list) { const x = res[p.id] && res[p.id][k]; if (x) (x.shared ? shared : alone).push(x.mbps); }
  const top = Math.max(.01, ...(alone.length ? alone : shared)), fair = shared.sort((a, b) => a - b)[Math.floor(shared.length * .75)] || 0; // what a server gets that isn't the bottleneck itself
  return { top, of: (r) => { const x = r[k]; return !x ? (r[k + 'Error'] ? 0 : top) : !x.shared || !alone.length ? x.mbps : Math.max(x.mbps, top * .6 * Math.min(1, x.mbps / fair) ** 2); } };
}
/**
 * Best first. A server is as good as its weakest side: 40 ms don't help when nothing comes through, and a fast line doesn't help
 * a call with half a second of delay. So the sides are multiplied, not added. Half the speed is a small step down, a tenth a big one.
 */
function benchRank(list, res) {
  const ok = list.filter((p) => res[p.id] && res[p.id].ping), down = benchGuess(ok, res, 'down'), up = benchGuess(ok, res, 'up');
  const quick = (ms) => 1 / (1 + (ms / 220) ** 1.2), speed = (g, r) => Math.max(.05, Math.log10(1 + 9 * g.of(r) / g.top));
  const points = (r) => { const v = benchVal(r, 'voice'); return 3 * Math.log(quick(benchVal(r, 'ping'))) + 4 * Math.log(speed(down, r)) + 1.5 * Math.log(speed(up, r)) + 2 * Math.log(v == null ? (r.voiceError ? .1 : 1) : quick(v)); };
  return ok.map((p) => ({ p, v: points(res[p.id]) })).sort((x, y) => y.v - x.v).map((x) => x.p);
}

const benchErr = (e) => String((e && e.message) || e).replace(/\.\s.*$/, '').replace(/^Speed test failed: /, '').replace(/^Speed test server did not answer$/, 'No answer').slice(0, 80);

/** starts a separate engine for these servers and calls fn with the ones that can be tested: [{ id, socks }] */
async function benchEngine(list, res, fn) {
  const all = { auto: true, pool: list };
  await resolveServerHosts(all); await fetchPins(all);
  const base = await api('benchPorts', { count: list.length, from: BENCH_BASE });
  const { config, ports } = V2Config.buildBenchConfig(state, list, base, { hostIps: rt.hostIps || {}, pins: rt.pins || {}, links: linkArgs() });
  for (const x of ports) if (x.error) res[x.id] = { error: benchErr(x.error) };
  const ok = ports.filter((x) => !x.error); if (!ok.length) return;
  await api('benchStart', { config: JSON.stringify(config), waitPort: ok[ok.length - 1].socks });
  try { await fn(ok); } finally { await api('benchStop').catch(() => {}); }
}

/**
 * Tests servers through a separate engine while the VPN keeps running (Crowd.cs does the measuring). kinds: any of ping, down,
 * up, voice. at: how many at the same time, 0 = all. Together they share the line, so `finals` of the best are measured once
 * more, alone. onStep is called whenever something is known.
 */
async function runBench(list, kinds, onStep, { at = 0, finals = 0, res = {}, seconds = 3.2 } = {}) {
  const B = rt.bench; if (B.running) throw new Error('A server test is already running');
  const tell = () => onStep && onStep(), work = ['up', 'down'].filter((k) => kinds.includes(k)), few = list.length <= Math.max(1, Math.min(4, finals)), one = at === 1 || few; // a handful is quicker, and exact, one by one
  Object.assign(B, { running: true, busy: new Map(), live: {}, part: 0, step: 'Starting…', line: {}, silent: 0 }); tell();
  const solo = work.length && (one || finals) ? (one ? 1 : .45) : 0; // the share of the time that measuring alone takes
  const take = (c, from, size) => {
    if (!c) return; B.busy.clear(); B.live = {};
    for (const [id, x] of Object.entries(c.servers)) { res[id] = { ...res[id], ...x.r }; if (res[id].ping) delete res[id].error; if (x.now.length) B.busy.set(id, new Set(x.now)); if (x.live != null) B.live[id] = x.live; }
    Object.assign(B.line, c.line); B.part = from + size * (one && work.length ? .15 : 1 - solo) * c.part; B.step = c.of ? `${c.stage}: ${c.done} of ${c.of}` : c.stage + '…'; tell();
  };
  const alone = async (x, i, n, from, size, next) => {
    B.busy.clear(); B.live = {}; const name = (list.find((p) => p.id === x.id) || {}).name || '', r = res[x.id];
    const watch = setInterval(async () => { const l = (await api('benchLive').catch(() => ({}))).alone; if (l && l.id === x.id) { B.busy.set(x.id, new Set([l.kind])); B.live = { [x.id]: l.mbps }; tell(); } }, 300);
    B.step = `${one ? '' : 'The best ones again, alone: '}${name} (${i + 1} of ${n})`; B.busy.set(x.id, new Set(work.slice(0, 1))); tell();
    try { const a = await api('benchAlone', { id: x.id, socks: x.socks, kinds: work, seconds, usual: r.ping ? r.ping.ms : 0, next: next ? next.socks : 0 }); for (const k of work) if (a[k]) r[k] = { ...a[k], bytes: a[k].bytes + ((r[k] || {}).bytes || 0) }; else if (!r[k]) r[k + 'Error'] = a[k + 'Error']; if (work.some((k) => a[k])) { r.final = true; B.silent = 0; } else B.silent++; } catch (e) { B.silent++; if (B.running) for (const k of work) if (!r[k]) r[k + 'Error'] = benchErr(e); }
    clearInterval(watch); B.busy.clear(); B.live = {}; B.part = from + size * (i + 1) / n; tell();
  };
  /** the best so far, alone: at least three; more of them while none reaches what all together got out of the line */
  const again = async () => {
    const pick = benchRank(list, res).slice(0, finals * 2);
    const run = async (ports) => {
      let i = 0; const queue = pick.map((p) => ports.find((x) => x.id === p.id)).filter(Boolean), full = (part) => work.every((k) => Math.max(0, ...queue.slice(0, i).map((x) => (res[x.id][k] && !res[x.id][k].shared ? res[x.id][k].mbps : 0))) >= part * (B.line[k] || 0));
      while (i < queue.length && B.running && B.silent < 2 && !(i >= 3 && full(.85)) && !(i >= finals && full(.5))) { await alone(queue[i], i, Math.max(i + 1, Math.min(queue.length, finals)), 1 - solo, solo, queue[i + 1]); i++; }
    };
    // with an engine of its own: some servers carry many streams over one connection, and there the last ones would wait behind what is left of the crowd's downloads
    B.busy.clear(); B.step = 'Getting ready to measure the best ones alone…'; tell(); if (pick.length) await benchEngine(pick, res, run);
  };
  try {
    const parts = Math.ceil(list.length / BENCH_PART);
    for (let n = 0; n < parts && B.running; n++) await benchEngine(list.slice(n * BENCH_PART, (n + 1) * BENCH_PART), res, async (ok) => {
      const poll = setInterval(async () => { take((await api('benchLive').catch(() => ({}))).crowd, n / parts, 1 / parts); }, 400);
      try { const c = await api('benchCrowd', { list: ok, kinds, at: few ? 1 : at }); clearInterval(poll); take(c, n / parts, 1 / parts); } finally { clearInterval(poll); }
      const up = ok.filter((x) => res[x.id] && res[x.id].ping);
      if (work.length && one) for (let i = 0; i < up.length && B.running; i++) await alone(up[i], i, up.length, (n + .15) / parts, .85 / parts, up[i + 1]);
    });
    if (work.length && finals && !one && B.running) await again();
  } finally { await api('benchStop').catch(() => {}); B.running = false; B.busy.clear(); B.live = {}; }
  return res;
}

// ---------- Tools → All servers ----------
const fmtMbps = (v) => (v >= 100 ? Math.round(v) : v >= 10 ? v.toFixed(1) : v >= 1 ? v.toFixed(1) : v.toFixed(2));
const benchState = () => { const b = (state.bench = state.bench || {}); for (const [k, v] of Object.entries({ at: 0, kinds: ['down', 'up', 'voice'], from: 'all', sort: 'rank', rev: false, res: {}, when: 0 })) if (!(k in b)) b[k] = v; return b; };
const benchPool = () => { const from = benchState().from; return state.profiles.filter((p) => !isNotice(p) && (from === 'all' || (from === 'mine' ? !p.subId : p.subId === from))); };
const BENCH_COLS = [['rank', '#'], ['name', 'Server'], ['ping', 'Ping'], ['voice', 'Calls'], ['down', 'Download'], ['up', 'Upload']];
const latClass = (ms) => (ms < 300 ? 'good' : ms < 800 ? 'mid' : 'bad');

function benchCell(p, k, res, top) {
  const B = rt.bench, r = res[p.id], now = !!(B.busy.get(p.id) && B.busy.get(p.id).has(k)), live = now && k !== 'voice' ? B.live[p.id] : null;
  if (now && live == null && !(r && r[k])) return '<span class="spin-dot"></span>';
  if (k === 'ping') { const v = live ?? r?.ping?.ms; return v != null ? `<span class="lat ${latClass(v)}">${v} ms</span>` : r && r.error ? `<span class="lat bad" title="${esc(r.error)}">${esc(/^No answer/.test(r.error) ? 'no answer' : 'failed')}</span>` : '<i>—</i>'; }
  if (k === 'voice') return r?.voice ? `<span class="lat ${latClass(r.voice.ms + 2 * r.voice.jitter + 15 * r.voice.loss)}" title="Round trip ${r.voice.ms} ms, wobbles by ${r.voice.jitter} ms, ${r.voice.loss}% of the packets lost">${r.voice.ms} ms${r.voice.loss ? ` · ${r.voice.loss}% lost` : ''}</span>` : r?.voiceError ? '<span class="lat bad" title="This server doesn’t carry UDP: calls and most games won’t work through it">no UDP</span>' : '<i>—</i>';
  const v = live ?? r?.[k]?.mbps; if (v == null) return r?.[k + 'Error'] ? `<span class="lat bad" title="${esc(r[k + 'Error'])}">failed</span>` : '<i>—</i>';
  const shared = live == null && r?.[k]?.shared; return `<span class="mb${shared ? ' shared' : ''}${live != null ? ' live' : ''}"${shared ? ' title="Measured while the servers shared your line"' : ''}>${fmtMbps(v)}</span><u style="--p:${Math.min(100, Math.round(v / (top[k + (live != null ? 'L' : shared ? 'S' : '')] || v || 1) * 100))}%"></u>`;
}
function benchTop(res) {
  const t = {}, put = (n, v) => { t[n] = Math.max(t[n] || 0, v || 0); }; for (const r of Object.values(res)) for (const k of ['down', 'up']) if (r[k]) put(k + (r[k].shared ? 'S' : ''), r[k].mbps);
  for (const [id, now] of rt.bench.busy) for (const k of now) put(k + 'L', rt.bench.live[id]); return t;
}
function benchOrder(list, res) {
  const s = benchState(), ranked = benchRank(list, res), place = new Map(ranked.map((p, i) => [p.id, i])), last = (p) => place.get(p.id) ?? 1e6;
  const by = s.sort === 'name' ? (a, b) => a.name.localeCompare(b.name) : s.sort === 'rank' ? (a, b) => last(a) - last(b) : (a, b) => { const x = benchVal(res[a.id], s.sort), y = benchVal(res[b.id], s.sort); return x == null || y == null ? (x == null) - (y == null) || last(a) - last(b) : BENCH[s.sort].high ? y - x : x - y; };
  const out = list.slice().sort(by); if (s.rev) out.reverse(); return { out, place };
}

/** order: put the rows into their (new) order; without it only the numbers change, so nothing moves under the mouse during a test */
function renderBench(order = true) {
  const box = $('benchTable'); if (!box || !box.offsetParent) return;
  const B = rt.bench, s = benchState(), res = s.res, list = benchPool(), top = benchTop(res), { out, place } = benchOrder(list, res);
  const fresh = order || box.dataset.n !== String(list.length) || !box.tBodies.length;
  if (fresh) {
    const was = new Map([...box.querySelectorAll('tr[data-id]')].map((r) => [r.dataset.id, r.offsetTop]));
    box.innerHTML = `<thead><tr>${BENCH_COLS.map(([k, t]) => `<th data-k="${k}" class="${k === 'name' || k === 'rank' ? '' : 'num'}${s.sort === k ? ' sorted' + ((k === 'name' || k === 'ping' || k === 'voice' || k === 'rank') !== s.rev ? ' asc' : '') : ''}">${t}${k === 'down' || k === 'up' ? ' <small>Mbps</small>' : ''}</th>`).join('')}<th></th></tr></thead><tbody>${out.map((p) => `<tr data-id="${esc(p.id)}"><td class="dim rank"></td><td class="nm"><b></b><span class="sub"></span></td>${['ping', 'voice', 'down', 'up'].map((k) => `<td class="num" data-c="${k}"></td>`).join('')}<td class="act"></td></tr>`).join('')}</tbody>`;
    box.dataset.n = list.length; box.classList.toggle('hidden', !list.length); $('benchEmpty').classList.toggle('hidden', !!list.length);
    if (was.size && !FX.still()) for (const r of box.tBodies[0].rows) { const y = was.get(r.dataset.id); if (y != null && Math.abs(y - r.offsetTop) > 2) r.animate([{ transform: `translateY(${y - r.offsetTop}px)` }, { transform: 'none' }], { duration: 520, easing: 'cubic-bezier(.3,.8,.2,1)' }); }
  }
  const byId = new Map(list.map((p) => [p.id, p])), put = (el, html) => { if (el.dataset.h !== html) { el.dataset.h = html; el.innerHTML = html; } };
  for (const row of box.tBodies[0].rows) {
    const p = byId.get(row.dataset.id); if (!p) continue; const c = row.cells, rank = place.get(p.id), used = p.id === state.activeId;
    put(c[0], rank == null || B.running ? '' : String(rank + 1)); put(c[1].firstChild, esc(p.name)); put(c[1].lastChild, esc((p.kind === 'outline' ? 'Outline' : p.protocol) + (res[p.id]?.final ? ' · measured alone' : '')));
    ['ping', 'voice', 'down', 'up'].forEach((k, i) => put(c[2 + i], benchCell(p, k, res, top)));
    put(c[6], used ? '<span class="tag auto">in use</span>' : '<button class="btn tinted small" data-use>Use</button>'); row.classList.toggle('busy', B.busy.has(p.id)); row.classList.toggle('best', !B.running && rank === 0); row.classList.toggle('dead', !!(res[p.id]?.error && !res[p.id].ping));
  }
  // the winners, each with its own button
  const tested = list.filter((p) => res[p.id]), win = B.running || !tested.length ? [] : [['Best overall', 'star', (benchRank(list, res).find((p) => res[p.id].final) || benchRank(list, res)[0]), (r) => [`${r.ping.ms} ms`, r.down && `↓ ${fmtMbps(r.down.mbps)}`, r.up && `↑ ${fmtMbps(r.up.mbps)}`].filter(Boolean).join(' · ')], ['Fastest download', 'down', benchBest(list, res, 'down'), (r) => fmtMbps(r.down.mbps) + ' Mbps'], ['Fastest upload', 'up', benchBest(list, res, 'up'), (r) => fmtMbps(r.up.mbps) + ' Mbps'], ['Best for calls and games', 'pad', benchBest(list, res, 'voice'), (r) => `${r.voice.ms} ms · ${r.voice.loss}% lost`]].filter((x) => x[2]);
  put($('benchWin'), win.map(([t, i, p, f]) => `<button class="sum win" data-use="${esc(p.id)}" title="${p.id === state.activeId ? 'You use this server now' : 'Use this server'}"><span class="k">${icon(i)}${t}</span><b>${esc(p.name)}</b><small>${esc(f(res[p.id]))}</small></button>`).join('')); $('benchWin').classList.toggle('hidden', !win.length);
  // the panel above
  const dead = tested.filter((p) => res[p.id].error && !res[p.id].ping), used = Object.values(res).reduce((a, r) => a + (r.down?.bytes || 0) + (r.up?.bytes || 0), 0);
  seg($('benchAt'), String(s.at)); $$('button', $('benchKinds')).forEach((b) => b.classList.toggle('on', s.kinds.includes(b.dataset.k)));
  const from = [['all', 'All servers'], ['mine', 'My servers'], ...state.subs.map((x) => [x.id, x.name])]; put($('benchFrom'), from.map(([v, t]) => `<option value="${esc(v)}">${esc(t)}</option>`).join('')); $('benchFrom').value = from.some((x) => x[0] === s.from) ? s.from : 'all'; $('benchFrom').disabled = B.running;
  $('benchStart').textContent = B.running ? 'Stop' : !list.length ? 'Add servers' : list.length === 1 ? 'Test the server' : `Test all ${list.length}`; $('benchStart').className = 'btn large ' + (B.running ? 'gray' : 'filled');
  $('benchBar').style.width = B.running ? Math.max(2, Math.min(100, B.part * 100)) + '%' : '0'; $('benchBar').parentElement.classList.toggle('idle', !B.running);
  $('benchNote').textContent = B.running ? B.step : s.when && tested.length ? `${tested.length - dead.length} of ${tested.length} answered · ${new Date(s.when).toLocaleString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' })}${used ? ` · used ${bytes(used)}` : ''}` : 'Your VPN keeps running during the test';
  $('benchFoot').classList.toggle('hidden', !tested.length || B.running); $('benchHint').classList.toggle('hidden', !Object.values(res).some((r) => r.down?.shared || r.up?.shared));
  $('benchDead').classList.toggle('hidden', !dead.length); $('benchDead').textContent = `Delete ${dead.length} that didn’t answer`;
}
let benchDue = 0; const benchSoon = () => { if (!benchDue) benchDue = setTimeout(() => { benchDue = 0; renderBench(false); }, 120); };

async function startBench(only) {
  const B = rt.bench, s = benchState(); if (B.running) { B.running = false; B.step = 'Stopping…'; renderBench(false); api('benchStop').catch(() => {}); return; }
  const list = only || benchPool(); if (!list.length) { toast('Add a server first'); return; }
  for (const id of Object.keys(s.res)) if (!state.profiles.some((p) => p.id === id)) delete s.res[id];
  for (const p of list) delete s.res[p.id]; if (!only) renderBench();
  const run = runBench(list, ['ping', ...s.kinds], () => { benchSoon(); if (only) renderServersSoon(); }, { at: s.at, finals: 4, res: s.res }); if (!only) renderBench();
  try { await run; } catch (e) { toast(e.message, 'err'); }
  for (const p of list) { const r = s.res[p.id]; if (r && r.ping) state.latency[p.id] = r.ping.ms; else if (r && r.error) state.latency[p.id] = -1; } // the Servers page and Auto's first choice use it too
  s.when = Date.now(); save(); renderBench(); renderServers();
}
let serversDue = 0; const renderServersSoon = () => { if (!serversDue) serversDue = setTimeout(() => { serversDue = 0; renderServers(); }, 400); };

$('benchStart').onclick = () => (rt.bench.running || benchPool().length ? startBench() : openAdd());
onSeg($('benchAt'), (v) => { benchState().at = Number(v); save(); renderBench(); });
$$('button', $('benchKinds')).forEach((b) => { b.onclick = () => { const s = benchState(), k = b.dataset.k; if (rt.bench.running) return; s.kinds = s.kinds.includes(k) ? s.kinds.filter((x) => x !== k) : ['down', 'up', 'voice'].filter((x) => x === k || s.kinds.includes(x)); save(); renderBench(false); }; });
$('benchFrom').onchange = (e) => { benchState().from = e.target.value; save(); renderBench(); };
$('benchTable').onclick = (e) => {
  const th = e.target.closest('th[data-k]'), tr = e.target.closest('tr[data-id]');
  if (th) { const s = benchState(); if (s.sort === th.dataset.k) s.rev = !s.rev; else { s.sort = th.dataset.k; s.rev = false; } save(); renderBench(); } else if (tr && e.target.closest('[data-use]')) { selectServer(tr.dataset.id); renderBench(false); }
};
$('benchWin').onclick = (e) => { const b = e.target.closest('[data-use]'); if (b) { selectServer(b.dataset.use); renderBench(false); } };
$('benchCopy').onclick = async () => {
  const s = benchState(), res = s.res, list = benchPool(), one = (p, i) => { const r = res[p.id] || {}; return [r.ping ? i + 1 : '-', p.name, r.ping ? r.ping.ms + ' ms' : 'no answer', r.voice ? `${r.voice.ms} ms, ${r.voice.loss}% lost` : r.voiceError ? 'no UDP' : '-', r.down ? fmtMbps(r.down.mbps) : '-', r.up ? fmtMbps(r.up.mbps) : '-'].join('\t'); };
  await api('copy', { text: ['#\tServer\tPing\tCalls\tDownload Mbps\tUpload Mbps', ...benchOrder(list, res).out.filter((p) => res[p.id]).map(one)].join('\n') }); toast('Results copied', 'ok');
};
$('benchDead').onclick = async () => {
  const res = benchState().res, dead = benchPool().filter((p) => res[p.id] && res[p.id].error && !res[p.id].ping); if (!dead.length) return; const subs = dead.some((p) => p.subId);
  if (!(await confirmBox(`Delete ${dead.length === 1 ? '1 server' : `${dead.length} servers`}?`, `${dead.slice(0, 4).map((p) => `“${p.name}”`).join(', ')}${dead.length > 4 ? ` and ${dead.length - 4} more` : ''} didn’t answer in this test.${subs ? ' Servers from a subscription come back with its next update.' : ''}`, { ok: 'Delete', danger: true }))) return;
  const gone = new Set(dead.map((p) => p.id)), inUse = gone.has(state.activeId); state.profiles = state.profiles.filter((p) => !gone.has(p.id)); for (const id of gone) delete res[id];
  if (inUse) { state.activeId = state.profiles[0]?.id || null; if (rt.connected) await disconnect(); } save(); render(); updateTray(); renderBench();
};

// ---------- Auto: pick by speed or voice, re-checked every N minutes ----------
const apiPort = () => Number(S().metricsPort || 10813) + 1;

async function autoTick() {
  if (!rt.connected || rt.busy || rt.bench.running || rt.tuning) return;
  const s = S();
  const pool = state.activeId === 'auto' ? rt.connPool : null; // as in the running config (auto-0, auto-1…)
  const bySpeed = !!(pool && s.autoBy && s.autoBy !== 'ping' && pool.length > 1);
  const upool = rt.udpPool; // as in the running config (udp-0, udp-1…)
  const voiceAuto = s.udpServer === 'auto' && upool && upool.length > 1;
  if (!bySpeed && !voiceAuto) return;
  const every = Math.max(1, Number(s.autoEvery) || 5) * 60000;
  if (rt.benchAt ? Date.now() - rt.benchAt < every : Date.now() - (rt.since || 0) < 15000) return; // first check once the connection settled
  if (rt.benchAt && rt.games && rt.games.playing.length) return; // a speed test would be felt in the game: wait until it's over
  rt.benchAt = Date.now();

  const list = [...new Set([...(bySpeed ? pool : []), ...(voiceAuto ? upool : [])])];
  const kinds = ['ping', ...(bySpeed ? [s.autoBy] : []), ...(voiceAuto ? ['voice'] : [])];
  let res;
  // all together first, then the three best alone: a quarter of the data one-by-one would take
  try { res = await runBench(list, [...new Set(kinds)], null, { at: 0, finals: 3, seconds: 2.5 }); } catch (e) { console.warn('auto check', e.message); return; }
  if (!rt.connected || pool !== rt.connPool || upool !== rt.udpPool) return; // reconnected meanwhile: the next check uses the new config

  if (bySpeed) {
    const best = benchBest(pool, res, s.autoBy);
    if (best) {
      const tag = 'auto-' + pool.indexOf(best);
      const r = res[best.id];
      const text = s.autoBy === 'voice' ? `voice ${r.voice.ms} ms` : `${fmtMbps(r[s.autoBy].mbps)} Mbps ${s.autoBy === 'down' ? 'download' : 'upload'}`;
      try {
        if (!rt.autoPick || rt.autoPick.tag !== tag) { await api('balancer', { apiPort: apiPort(), balancer: 'best', target: tag }); if (rt.runCfg && (rt.runCfg.routing.balancers || []).some((x) => x.tag === 's.best')) await api('balancer', { apiPort: apiPort(), balancer: 's.best', target: 's.' + tag }); }
        rt.autoPick = { tag }; rt.autoNow = { name: best.name, text };
        renderHome(); renderServers();
      } catch (e) { console.warn('switch', e.message); }
    }
  }
  if (voiceAuto) {
    const best = benchBest(upool, res, 'voice');
    if (best) {
      const tag = 'udp-' + upool.indexOf(best);
      try {
        if (!rt.voicePick || rt.voicePick.tag !== tag) await api('balancer', { apiPort: apiPort(), balancer: 'voice', target: tag });
        rt.voicePick = { tag, name: best.name, ms: res[best.id].voice.ms };
        const sub = $('udpServerSub');
        if (sub && S().udpServer === 'auto') sub.textContent = `Using ${best.name} · voice ${res[best.id].voice.ms} ms`;
      } catch (e) { console.warn('voice switch', e.message); }
    }
  }
}
setInterval(() => { autoTick().catch((e) => console.warn(e)); }, 20000);
