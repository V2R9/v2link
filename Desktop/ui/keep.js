// V2Link Desktop — keeping the connection alive without cutting it.
// Every few seconds: does something still come in through the VPN? Only when it falls silent, and a question of our own stays
// without an answer too, the servers themselves are asked, by a separate engine. Then it is known what is wrong:
//   the server answers there  → only our connections to it are stuck: new ones are opened, whatever still works goes on
//   it doesn't, another does  → that one stands in until the chosen server is back
//   nobody answers            → the internet itself is down; nothing is touched, it comes back by itself
// The core is never restarted for this: that would end every download, call and answer that is still on its way.
// Loaded after bench.js; shares app.js's helpers and state.
'use strict';

rt.watch = { got: 0, sent: 0, heard: 0, last: 0, wait: 45000 };

/** do these servers answer? asked through an engine of their own, so nothing that is stuck here gets in the way */
async function askServers(list) {
  const res = {}; if (rt.bench.running || rt.tuning) return null;
  Object.assign(rt.bench, { running: true, busy: new Map(), live: {}, part: .5, step: 'Checking whether your servers answer…' });
  try { await benchEngine(list, res, async (ok) => { const c = await api('benchCrowd', { list: ok, kinds: [], at: 0 }); for (const [id, x] of Object.entries(c.servers)) res[id] = x.r; }); }
  finally { rt.bench.running = false; }
  return res;
}
/** many streams inside a few connections: when one of those gets stuck, everything new lands in it too */
const sharesConnections = (p) => { const ss = (p.outbound && p.outbound.streamSettings) || {}; return ['xhttp', 'splithttp', 'grpc', 'http', 'h2', 'kcp'].includes(ss.network) || ['hysteria', 'hysteria2', 'wireguard'].includes(p.outbound && p.outbound.protocol) || V2Config.muxActive(S(), p); };

async function watchTunnel() {
  const w = rt.watch, now = Date.now(), st = rt.stats || {}, came = (st.vpnDown || 0) - w.got, went = (st.vpnUp || 0) - w.sent; w.got = st.vpnDown || 0; w.sent = st.vpnUp || 0;
  if (!rt.connected || rt.busy || rt.bench.running || rt.tuning || now - (rt.since || 0) < 12000) { w.heard = now; return; }
  // something came in: it works, however slow. A test of our own would only time out behind a big upload, and prove nothing
  if (came > 600 || came < 0) { w.heard = now; return; }
  const weak = state.links && state.links.weak, silent = now - (w.heard || now); if (went > 0) w.asked = now; const asking = now - (w.asked || 0) < 6000;
  if (silent < (asking || (weak && weak.on && weak.watch) ? 6000 : 15000) || (went > 40000 && silent < 25000)) return; // a big upload fills the line; the answers come when it is through
  const P = probePorts(); let r; try { r = await api('health', { port: P.vpn, directPort: P.direct, timeout: 8000 }); } catch (e) { return; }
  if (r.ok) { w.heard = Date.now(); return; }
  if (!r.internet || rt.busy || !rt.connected || Date.now() - w.last < 20000) return; // without any internet there is nothing to change here
  w.last = Date.now(); await rescue();
}

async function rescue() {
  const p = activeProfile(); if (!p || p.none) return; const now = running(p), w = rt.watch;
  if (!p.auto) forgetHosts(now); // it may have moved
  const others = p.auto ? [] : S().failover === false ? [] : state.profiles.filter((x) => x.id !== now.id && !isNotice(x) && x.outbound), res = await askServers(p.auto ? rt.connPool : [now, ...others].slice(0, 40)); if (!res || !rt.connected || rt.busy) return;
  const answers = (x) => !!(res[x.id] && res[x.id].ping), best = (list) => list.filter(answers).sort((a, b) => benchVal(res[a.id], 'ping') - benchVal(res[b.id], 'ping'))[0];
  if (p.auto) {
    const b = best(rt.connPool); if (!b) return; const tag = 'auto-' + rt.connPool.indexOf(b);
    for (const [name, t] of [['best', tag], ['s.best', 's.' + tag]]) if ((rt.runCfg && rt.runCfg.routing.balancers || []).some((x) => x.tag === name)) await api('balancer', { apiPort: apiPort(), balancer: name, target: t });
    rt.autoPick = { tag }; rt.autoNow = { name: b.name, text: res[b.id].ping.ms + ' ms' }; rt.benchAt = 0; api('note', { msg: `The server stopped answering; Auto moved to ${b.name}` }).catch(() => {}); renderHome(); return;
  }
  if (answers(now)) {
    if (!sharesConnections(now) || !(await applyLive(p, ['proxy', 's.proxy']).catch(() => false))) return;
    api('note', { msg: `Connections to ${now.name} were stuck; opened new ones` }).catch(() => {}); return;
  }
  if (rt.standIn && answers(p)) return standIn(null);
  const b = best(others); if (b) await standIn(b); else if (now === p && w.told !== p.id) { w.told = p.id; toast(`${p.name} doesn’t answer${others.length ? ', and neither do your other servers' : ''}`, 'err'); }
}

/** another server carries the traffic for a while; null: back to the chosen one */
async function standIn(x) {
  const p = activeProfile(), was = rt.standIn; if (!p || p.auto || p.none) return; rt.standIn = x && x.id !== p.id ? x : null;
  let ok = false; try { ok = await applyLive(p); } catch (e) { console.warn('stand-in', e.message); }
  if (!ok) { rt.standIn = was; return; }
  const msg = rt.standIn ? `${p.name} doesn’t answer. Using ${rt.standIn.name} until it’s back` : `${p.name} is back`; toast(msg, rt.standIn ? '' : 'ok'); api('note', { msg }).catch(() => {}); if (document.hidden) api('notify', { title: 'V2Link', text: msg }).catch(() => {});
  rt.watch.backAt = Date.now(); rt.watch.wait = 45000; rt.watch.good = 0; renderHome(); updateTray();
}
/** is the chosen server back? asked less and less often; it has to answer twice */
async function lookBack() {
  const w = rt.watch, p = activeProfile(); if (!rt.standIn || !p || !rt.connected || rt.busy || Date.now() - (w.backAt || 0) < w.wait) return; w.backAt = Date.now();
  const res = await askServers([p]); if (!res) return;
  if (res[p.id] && res[p.id].ping) { w.wait = 15000; if (++w.good >= 2) await standIn(null); } else { w.good = 0; w.wait = Math.min(300000, w.wait * 1.6); }
}

/**
 * In Whole PC mode every program asks V2Link for the addresses of sites. Asked outside the VPN, some networks simply don't answer,
 * and then nothing opens although the VPN works. Twice without any answer: from then on the questions go through the VPN.
 */
async function watchNames() {
  const w = rt.watch, p = activeProfile(); if (!rt.connected || rt.busy || rt.mode !== 'tun' || rt.dnsVpn || w.naming || S().dnsViaVpn !== false || !p || p.none || Date.now() - (w.namesAt || 0) < (w.noNames ? 4000 : 30000) || Date.now() - (rt.since || 0) < 5000) return;
  w.naming = true;
  const r = await api('dnsTest', { servers: [{ id: 'sys', addr: 'system' }], domain: `v${Math.random().toString(36).slice(2, 9)}.example.com`, timeout: 4000 }).catch(() => null); w.namesAt = Date.now();
  w.naming = false;
  if (!r || !r.sys || r.sys.error !== 'No answer') { w.noNames = 0; return; } // "there is no such name" is an answer too
  w.noNames = (w.noNames || 0) + 1; if (w.noNames < 2) return;
  rt.dnsVpn = 'live'; rt.dnsVpnKey = dnsKey(); let ok = false; try { ok = await applyLive(p); } catch (e) { console.warn('names', e.message); }
  if (!ok) { rt.dnsVpn = false; w.noNames = 0; return; }
  state.namesDead = { net: linkMainId(), at: Date.now() }; save(); // the next start does it from the beginning
  const msg = 'Name lookups got no answer outside the VPN, so they go through it now'; toast(msg, 'ok'); api('note', { msg }).catch(() => {});
}

setInterval(() => {
  const w = rt.watch; if (w.running) return; w.running = true;
  watchTunnel().then(lookBack).catch((e) => console.warn('watch', e.message)).finally(() => { w.running = false; });
}, 2500);
setInterval(() => { watchNames().catch((e) => { rt.watch.naming = false; console.warn('names', e.message); }); }, 2500);
