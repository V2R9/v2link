// V2Link Desktop — server tests: compare every server by ping, download, upload or voice (UDP),
// and let Auto pick by speed or voice, re-checked on a timer and switched without reconnecting.
// Loaded after features.js; shares app.js's helpers and state.
'use strict';

const BENCH_BASE = 10840; // test ports: two per server (HTTP for speed and ping, SOCKS for UDP)
rt.bench = { running: false, by: 'ping', res: {}, at: 0, now: '' };

// lower is better for ping and voice, higher for speeds
const BENCH = {
  ping: { score: (r) => (r.ping ? r.ping.avg ?? r.ping.ms : null), high: false },
  down: { score: (r) => (r.down ? r.down.mbps : null), high: true },
  up: { score: (r) => (r.up ? r.up.mbps : null), high: true },
  // voice: what you hear is the round trip plus how much it wobbles, and lost packets hurt most
  voice: { score: (r) => (r.voice ? r.voice.ms + 2 * r.voice.jitter + 15 * r.voice.loss : null), high: false },
};

function benchBest(list, res, by) {
  const m = BENCH[by];
  const scored = list.map((p) => ({ p, v: res[p.id] ? m.score(res[p.id]) : null })).filter((x) => x.v != null && !(m.high && x.v <= 0));
  if (!scored.length) return null;
  scored.sort((a, b) => (m.high ? b.v - a.v : a.v - b.v));
  return scored[0].p;
}

const benchErr = (e) => String((e && e.message) || e).replace(/\.\s.*$/, '').replace(/^Speed test failed: /, '').slice(0, 80);

// Tests the given servers one after another through a separate Xray. kinds: subset of ['ping', 'down', 'up', 'voice'].
async function runBench(list, kinds, onStep) {
  if (rt.bench.running) throw new Error('A server test is already running');
  rt.bench.running = true;
  const res = {};
  try {
    const all = { auto: true, pool: list };
    await resolveServerHosts(all);
    await fetchPins(all);
    const { config, ports } = V2Config.buildBenchConfig(state, list, BENCH_BASE, { hostIps: rt.hostIps || {}, pins: rt.pins || {} });
    for (const x of ports) if (x.error) res[x.id] = { error: benchErr(x.error) };
    const ok = ports.filter((x) => !x.error);
    if (!ok.length) throw new Error('None of these servers can be tested here');
    await api('benchStart', { config: JSON.stringify(config), waitPort: ok[ok.length - 1].socks });
    for (let i = 0; i < ok.length && rt.bench.running; i++) {
      const pt = ok[i];
      const r = (res[pt.id] = {});
      const step = (k) => onStep && onStep(pt.id, i, ok.length, k);
      step('ping');
      try { r.ping = await api('benchSpeed', { kind: 'ping', port: pt.http, seconds: 3 }); }
      catch (e) { r.error = benchErr(e); continue; } // no answer: skip the rest for this server
      for (const k of ['down', 'up']) {
        if (!kinds.includes(k) || !rt.bench.running) continue;
        step(k);
        try { r[k] = await api('benchSpeed', { kind: k, port: pt.http, seconds: 4 }); } catch (e) { r.error = benchErr(e); }
      }
      if (kinds.includes('voice') && rt.bench.running) {
        step('voice');
        try { r.voice = await api('udpPing', { port: pt.socks, count: 12 }); } catch (e) { r.voiceError = benchErr(e); }
      }
    }
  } finally {
    await api('benchStop').catch(() => {});
    rt.bench.running = false;
  }
  return res;
}

// ---------- Tools → Compare Servers ----------
const fmtMbps = (v) => (v >= 100 ? Math.round(v) : v.toFixed(1));
function benchLine(r) {
  if (!r) return '';
  const parts = [];
  if (r.ping) parts.push(`${r.ping.ms} ms`);
  if (r.down) parts.push(`↓ ${fmtMbps(r.down.mbps)} Mbps`);
  if (r.up) parts.push(`↑ ${fmtMbps(r.up.mbps)} Mbps`);
  if (r.voice) parts.push(`voice ${r.voice.ms} ms ±${r.voice.jitter}${r.voice.loss ? ` · ${r.voice.loss}% lost` : ''}`);
  else if (r.voiceError) parts.push('no UDP');
  if (!parts.length && r.error) parts.push(r.error);
  return parts.join(' · ');
}

function renderBench() {
  if (!$('benchList')) return;
  const b = rt.bench;
  seg($('benchBy'), b.by);
  const m = BENCH[b.by];
  const list = state.profiles.filter((p) => !isNotice(p));
  const val = (p) => (b.res[p.id] ? m.score(b.res[p.id]) : null);
  const sorted = list.slice().sort((x, y) => {
    const a = val(x), c = val(y);
    if (a == null && c == null) return 0;
    if (a == null) return 1;
    if (c == null) return -1;
    return m.high ? c - a : a - c;
  });
  const best = benchBest(list, b.res, b.by);
  $('benchList').innerHTML = !list.length ? '<div class="empty-row">Add servers to compare them.</div>' : sorted.map((p) => {
    const r = b.res[p.id];
    const testing = b.running && b.now === p.id;
    const sub = testing ? 'Testing…' : r ? (benchLine(r) || 'Not tested') : 'Not tested';
    const bad = r && r.error && !r.ping;
    return `<div class="row bench-row${p === best ? ' best' : ''}" data-id="${esc(p.id)}">
      <span class="row-main"><span class="row-title">${esc(p.name)}${p === best ? ' <span class="tag auto">best</span>' : ''}</span>
      <span class="row-sub${bad ? ' bad' : ''}">${esc(sub)}</span></span>
      ${p.id === state.activeId ? '<span class="row-value">In use</span>' : `<button class="btn tinted small" data-use="${esc(p.id)}">Use</button>`}</div>`;
  }).join('');
  $$('[data-use]', $('benchList')).forEach((x) => { x.onclick = () => { selectServer(x.dataset.use); renderBench(); }; });
  $('benchStart').textContent = b.running ? 'Stop' : 'Test All Servers';
  $('benchStart').className = 'btn ' + (b.running ? 'gray' : 'filled');
  $('benchNote').textContent = b.running ? `Testing ${b.step || ''}…`
    : b.at ? `Tested ${new Date(b.at).toLocaleTimeString()}. Each server is tested on its own, so the VPN keeps running.`
      : 'Tests every server on its own while the VPN keeps running. Download and upload use some data (a few MB per server).';
}

onSeg($('benchBy'), (v) => { rt.bench.by = v; renderBench(); });
$('benchStart').onclick = async () => {
  const b = rt.bench;
  if (b.running) { b.running = false; api('benchStop').catch(() => {}); renderBench(); return; }
  const list = state.profiles.filter((p) => !isNotice(p)).slice(0, 24);
  if (!list.length) { toast('Add a server first'); return; }
  const kinds = ['ping', ...(b.by === 'ping' ? [] : [b.by])];
  b.res = {}; b.now = '';
  const label = { ping: 'ping', down: 'download', up: 'upload', voice: 'voice' };
  const run = runBench(list, kinds, (id, i, n, k) => {
    b.now = id; const p = list.find((x) => x.id === id);
    b.step = `${p ? p.name : ''} (${i + 1} of ${n}) · ${label[k] || ''}`; renderBench();
  });
  renderBench();
  try { Object.assign(b.res, await run); b.at = Date.now(); }
  catch (e) { toast(e.message, 'err'); }
  b.now = ''; renderBench();
};

// ---------- Auto: pick by speed or voice, re-checked every N minutes ----------
const apiPort = () => Number(S().metricsPort || 10813) + 1;

async function autoTick() {
  if (!rt.connected || rt.busy || rt.bench.running) return;
  const s = S();
  const pool = state.activeId === 'auto' ? rt.connPool : null; // as in the running config (auto-0, auto-1…)
  const bySpeed = !!(pool && s.autoBy && s.autoBy !== 'ping' && pool.length > 1);
  const upool = rt.udpPool; // as in the running config (udp-0, udp-1…)
  const voiceAuto = s.udpServer === 'auto' && upool && upool.length > 1;
  if (!bySpeed && !voiceAuto) return;
  const every = Math.max(1, Number(s.autoEvery) || 5) * 60000;
  if (rt.benchAt ? Date.now() - rt.benchAt < every : Date.now() - (rt.since || 0) < 15000) return; // first check once the connection settled
  rt.benchAt = Date.now();

  const list = [...new Set([...(bySpeed ? pool : []), ...(voiceAuto ? upool : [])])];
  const kinds = ['ping', ...(bySpeed ? [s.autoBy] : []), ...(voiceAuto ? ['voice'] : [])];
  let res;
  try { res = await runBench(list, [...new Set(kinds)]); } catch (e) { console.warn('auto check', e.message); return; }
  Object.assign(rt.bench.res, res); rt.bench.at = Date.now();
  if (!rt.connected || pool !== rt.connPool || upool !== rt.udpPool) return; // reconnected meanwhile: the next check uses the new config

  if (bySpeed) {
    const best = benchBest(pool, res, s.autoBy);
    if (best) {
      const tag = 'auto-' + pool.indexOf(best);
      const r = res[best.id];
      const text = s.autoBy === 'voice' ? `voice ${r.voice.ms} ms` : `${fmtMbps(r[s.autoBy].mbps)} Mbps ${s.autoBy === 'down' ? 'download' : 'upload'}`;
      try {
        if (!rt.autoPick || rt.autoPick.tag !== tag) await api('balancer', { apiPort: apiPort(), balancer: 'best', target: tag });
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
  renderBench();
}
setInterval(() => { autoTick().catch((e) => console.warn(e)); }, 20000);
renderBench();
