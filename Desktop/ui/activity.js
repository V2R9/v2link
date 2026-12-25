// V2Link Desktop: Activity. What is online on this PC, where it goes, how much it uses, and one switch to keep a program offline.
'use strict';
Object.assign(rt, { flows: new Map(), udp: new Set(), use: {}, usage: { exact: false, apps: {}, names: {} }, netView: 'apps', netFilter: 'all', sorts: {}, useDays: 1 });
const isLoop = (ip) => /^127\./.test(ip) || ip === '::1';
const TUN_ADDRS = new Set([V2Config.TUN_V4, V2Config.TUN_V6]);
const exeOf = (key) => String(key || '').split('|')[0].split('\\').pop();

// ---------- which program is it ----------
const STORE_APP = /\\windowsapps\\([^\\_]+)_[^\\]*_([a-z0-9]+)(?=\\)/, NUMBERED = /\\(?:app-|v)?\d+(?:\.\d+){1,4}(?:-[a-z0-9]+)?(?=\\)/g;
/** One name for a program, the same before and after an update. An app from the Microsoft Store is one program, however many files it has. */
function programKey(p) { p = String(p || '').toLowerCase(); const m = STORE_APP.exec(p); return m ? `store:${m[1]}_${m[2]}` : p.replace(NUMBERED, '\\*'); }

/** What keeps programs offline: the firewall list, a decision under "Ask to connect", or a routing rule. */
function blockedPrograms() {
  const m = new Map();
  for (const r of S().rules) if (r.type === 'app' && r.action === 'block' && r.enabled !== false) m.set('name:' + exeOf(r.value).toLowerCase(), { by: 'rule', item: r, path: r.path || r.value });
  for (const g of (rt.guard && rt.guard.rules) || []) if (g.action === 'block') m.set(programKey(g.path), { by: 'guard', item: g, path: g.path });
  for (const a of state.firewall.apps) if (a.enabled !== false && a.path) m.set(programKey(a.path), { by: 'fw', item: a, path: a.path });
  return m;
}
const blockOf = (m, key) => m.get(programKey(key)) || m.get('name:' + exeOf(key).toLowerCase()) || null;

/** The engine compares names letter by letter: a rule for "chrome.exe" misses "Chrome.exe". How Windows writes a name is learned when the program shows up, and the rules follow at once. */
function learnNames(names) {
  const have = new Set([...S().rules.filter((r) => r.type === 'app').flatMap((r) => [exeOf(r.value), exeOf(r.path)]), ...state.firewall.apps.flatMap((a) => [exeOf(a.path), ...(a.files || [])])]), want = new Set([...have].map((n) => n.toLowerCase())); let fresh = false;
  for (const n of new Set(names)) { const low = String(n || '').toLowerCase(); if (!low || n === low || have.has(n) || !want.has(low)) continue; const all = state.exeNames || (state.exeNames = {}), l = all[low] || (all[low] = []); if (!l.includes(n)) { l.push(n); if (l.length > 4) l.shift(); fresh = true; } }
  if (fresh) { save(); reconnectSoon(); }
}

// ---------- where a connection goes ----------
/** [label, colour, kind] of a way out of the engine */
function wayOf(out) {
  if (out === 'block') return ['Blocked', 'fw', 'blocked'];
  if (out === 'direct') return ['Direct', 'direct', 'direct'];
  if (out === 'lan') return ['V2Link LAN', 'vpn', 'vpn'];
  const own = /^(?:s\.)?srv-(.+)$/.exec(out), p = own && state.profiles.find((x) => x.id === own[1]);
  return [p ? p.name : 'VPN', 'vpn', 'vpn'];
}
const ROUTE_LABEL = { vpn: ['VPN', 'vpn', 'vpn'], tunnel: ['Tunnel', 'tun', 'vpn'], direct: ['Direct', 'direct', 'direct'], blocked: ['Blocked', 'fw', 'blocked'], lan: ['Home network', 'local', 'direct'] };

function classify(c, blocked = blockedPrograms()) {
  c.flow = null;
  if (c.s === 'LISTEN' || c.p === 'UDP') return 'listen';
  if (c.own) return rt.connected && (c.pid === rt.pid || c.pid === rt.info.pid) && rt.serverIps.has(c.ra) ? 'tunnel' : 'own';
  const s = S(), loop = isLoop(c.ra), inside = rt.connected && (loop ? c.rp === s.socksPort || c.rp === s.httpPort : rt.mode === 'tun' && TUN_ADDRS.has(c.la));
  if (!inside && (loop || isLoop(c.la))) return 'local';
  if (blockOf(blocked, c.key)) return 'blocked';
  if (c.ra && state.firewall.ips.some((x) => x.enabled !== false && ipInRule(c.ra, x.value))) return 'blocked';
  if (inside) { const f = rt.flows.get('tcp:' + c.lp); c.flow = f && (loop || f.port === c.rp) ? f : null; const r = c.flow ? null : ruleForConn(c, S().rules); return c.flow ? wayOf(c.flow.out)[2] : r ? { direct: 'direct', block: 'blocked' }[r.action] || 'vpn' : 'vpn'; }
  return c.cc === 'LAN' ? 'lan' : 'direct';
}

// ---------- the live data ----------
/** Asks Windows what is online. Calls that come while an answer is on its way share it. */
function refreshConns(force) {
  if (rt.paused && !force && rt.page === 'network') return Promise.resolve();
  if (!rt.netRun) rt.netRun = readNetwork().catch((e) => console.warn('activity', e.message)).finally(() => { rt.netRun = null; });
  return rt.netRun;
}
async function readNetwork() {
  const view = rt.page === 'network' ? rt.netView : '', days = rt.useDays;
  const [net, now, use] = await Promise.all([api('conns'), view ? api('appsNow') : null, view === 'usage' ? api('dataUse', { days }) : null]);
  const blocked = blockedPrograms(); rt.udp = new Set(net.udp); for (const c of net.list) c.route = classify(c, blocked); rt.conns = net.list;
  if (now) rt.usage = now; if (use) rt.use[days] = use; learnNames(net.list.map((c) => c.n));
  $('navConns').textContent = online().reduce((a, c) => a + (c.count || 1), 0) || '';
  if (rt.page === 'network') { const seen = rt.netView + rt.useDays; renderNetwork({ now: rt.netSeen !== seen }); rt.netSeen = seen; } // the first look at a table is in order right away
  if (rt.page === 'home') renderActivity();
  loadIcons(rt.conns.map((c) => c.key));
}
/** connections of programs to somewhere else (V2Link's own only carry them) */
const online = () => rt.conns.filter((c) => !['listen', 'local', 'own', 'tunnel'].includes(c.route));

async function loadIcons(paths) {
  const need = [...new Set(paths.map((p) => String(p || '').split('|')[0]))].filter((p) => p.includes('\\') && !(p in rt.icons)); if (!need.length) return;
  need.forEach((p) => { rt.icons[p] = ''; });
  for (let i = 0; i < need.length; i += 40) {
    const got = await api('icons', { paths: need.slice(i, i + 40) }).catch(() => null); if (!got) continue; Object.assign(rt.icons, got);
    if (rt.page === 'network') renderNetwork();
    if (rt.page === 'home') { renderActivity(); renderHomeUse(true); }
    if (rt.page === 'rules') renderRules();
    if (rt.page === 'firewall') renderFirewall();
    if (rt.page === 'boost') liveShow();
    if ($('pickSheet').classList.contains('open')) renderPick();
  }
}
function appIcon(path, name) {
  const src = rt.icons[String(path || '').split('|')[0]];
  return src ? `<img class="app-ico" src="${src}" alt="">` : `<span class="app-ico ph">${esc((name || '?')[0].toUpperCase())}</span>`;
}
const ccBadge = (cc) => cc ? `<span class="cc ${cc === 'LAN' ? 'lan' : ''}" title="${esc(cc === 'LAN' ? 'Home network' : regionName(cc))}">${esc(cc)}</span>` : '';

/** In Whole PC mode the engine only sees addresses. The name a program asked for is in Windows' own list, see NetStat.ReverseDns. */
const nameOf = (host) => (V2Common.isIp(host) && rt.rdns[host]) || '';
async function loadRdns(ips) {
  if (rt.rdnsBusy) return; const now = Date.now(), asked = rt.rdnsAsked || (rt.rdnsAsked = new Map()), need = [...new Set(ips)].filter((ip) => { const a = asked.get(ip); return ip && !(ip in rt.rdns) && !isLoop(ip) && (!a || (a.n < 3 && now - a.at > 9000)); }).slice(0, 300); if (!need.length) return;
  rt.rdnsBusy = true; if (asked.size > 6000) asked.clear(); for (const ip of need) asked.set(ip, { n: ((asked.get(ip) || {}).n || 0) + 1, at: now });
  const show = (got) => { if (!Object.keys(got).length) return; Object.assign(rt.rdns, got); if (rt.page === 'network' && (rt.netView === 'conns' || rt.netView === 'sites')) renderNetwork(); if (rt.page === 'home') renderActivity(); };
  try { show(await api('rdns', { ips: need, quick: true })); } catch (e) { /* the names are an extra */ }
  rt.rdnsBusy = false; const left = need.filter((ip) => !(ip in rt.rdns)).slice(0, 24); if (rt.ptrBusy || !left.length) return; // the rest is looked up backwards, which takes its time
  rt.ptrBusy = true; try { show(await api('rdns', { ips: left })); } catch (e) { /* no name then */ } rt.ptrBusy = false;
}

/** What programs asked the engine for: names of sites, and the way each connection took. */
async function pollAccess() {
  if (!rt.connected || !S().accessLog) return; const list = await api('access').catch(() => null); if (!list || !list.length) return;
  for (const r of list) {
    if (r.site) rt.rdns[r.host] = r.site; const t = r.t || Date.now(), out = plainTag(r.out), id = `${r.p}:${r.lp}`, k = `${r.host}:${r.port}`; rt.flows.delete(id); rt.flows.set(id, { p: r.p, lp: r.lp, host: r.host, port: r.port, out, n: r.n, key: r.path, name: r.name, cc: r.cc, at: t });
    let x = rt.sites.get(k); if (!x) rt.sites.set(k, x = { host: r.host, port: r.port, count: 0, apps: new Map(), at: t, cc: r.cc }); x.count++; x.last = t; x.out = out; if (r.n) x.apps.set(r.name || r.n, r.path);
  }
  learnNames(list.map((r) => r.n)); for (const k of rt.flows.keys()) { if (rt.flows.size <= 4000) break; rt.flows.delete(k); }
  if (rt.sites.size > 3000) rt.sites = new Map([...rt.sites].sort((a, b) => b[1].last - a[1].last).slice(0, 2000));
  if (rt.page === 'home') renderActivity();
}

// ---------- the five tables ----------
const more = '<button class="more" data-more title="More">' + ICON.more + '</button>', dash = '<span class="sub">–</span>';
const appCell = (key, name, sub) => `<div class="appcell">${appIcon(key, name)}<span>${esc(name)}<br><span class="sub">${sub || '&nbsp;'}</span></span></div>`;
const pill = ([label, cls]) => `<span class="pill ${cls}">${esc(label)}</span>`;
const netSwitch = (a) => a.fixed ? '<span class="sub" title="Windows and V2Link need this one">needed</span>' : `<label class="switch" title="${a.block ? 'Offline. Switch on to give it the internet back' : 'Online. Switch off to keep it offline'}"><input type="checkbox" data-net ${a.block ? '' : 'checked'} aria-label="Internet for ${esc(a.name)}"><i></i></label>`;
const rate = (d, u) => d + u < 100 ? dash : `<span class="rate"><i class="d">↓</i>${speed(d)}<br><i class="u">↑</i>${speed(u)}</span>`;
const isFixed = (key) => !String(key).includes('\\') || /\\(svchost|lsass|services|wininit|winlogon|csrss|smss)\.exe$/i.test(key) || /\|(.*,)?(dnscache|dhcp|nsi|nlasvc|netprofm|bfe|mpssvc|rpcss|rpceptmapper|dcomlaunch|winhttpautoproxysvc|wlansvc|wcmsvc|dot3svc|lsm|iphlpsvc|cryptsvc|sharedaccess)(,|$)/i.test(key);

/** programs that are online, used something today, or are kept offline */
function appRows() {
  const all = new Map(), blocked = blockedPrograms(), use = rt.usage.apps || {}, names = rt.usage.names || {};
  const row = (key, name) => { const k = programKey(key); let a = all.get(k); if (!a) all.set(k, a = { k, key, name: name || names[key] || exeOf(key).replace(/\.exe$/i, ''), svc: '', pids: new Set(), n: 0, ways: {}, ccs: new Set(), now: [0, 0], day: [0, 0], block: blockOf(blocked, key), fixed: isFixed(key) }); return a; };
  for (const c of online()) { const a = row(c.key, c.name), n = c.count || 1; a.n += n; a.pids.add(c.pid); if (c.svc) a.svc = c.svc; const w = c.flow ? wayOf(c.flow.out) : ROUTE_LABEL[c.route]; a.ways[w[0]] = (a.ways[w[0]] || 0) + n; a.way = w; const cc = c.cc === 'LAN' ? '' : c.cc || (c.flow && c.flow.cc); if (cc && cc !== 'LAN') a.ccs.add(cc); }
  for (const [key, u] of Object.entries(use)) { if (u[2] + u[3] < 20000 && u[0] + u[1] < 100 && !all.has(programKey(key))) continue; const a = row(key); a.now[0] += u[0]; a.now[1] += u[1]; a.day[0] += u[2]; a.day[1] += u[3]; if (key.includes('|')) a.svc = a.svc || a.name; }
  if ($('netSearch').value.trim()) for (const r of rt.running || []) { const old = all.get(programKey(r.key)), a = old || row(r.key, r.name); if (!old || !a.n) { r.pids.forEach((x) => a.pids.add(x)); a.svc = a.svc || r.svc; } } // a search also finds what runs without being online
  for (const [k, b] of blocked) if (![...all.values()].some((a) => a.block && a.block.item === b.item)) { const a = row(k.startsWith('name:') && !String(b.path).includes('\\') ? exeOf(b.path) : b.path, b.item.title || (b.by === 'guard' ? b.item.name : exeOf(b.path).replace(/\.exe$/i, ''))); a.block = b; a.fixed = false; }
  return [...all.values()];
}
const wayCell = (a) => { if (a.block) return pill(['Blocked', 'fw']); const w = Object.keys(a.ways); return !w.length ? dash : w.length === 1 ? pill(a.way) : `<span class="pill" title="${esc(w.map((x) => `${x} ${a.ways[x]}`).join(' · '))}">Mixed</span>`; };

/** one line per program and place, however many connections that takes */
function connRows() {
  const all = new Map(), add = (key, name, host, port, p, c) => { const k = `${key}|${host}|${port}|${p}`; let x = all.get(k); if (!x) all.set(k, x = { k, key, name, host, port, p, n: 0, wait: 0, pids: new Set(), ips: new Set(), cc: '', way: null, svc: c.svc || '' }); return x; };
  for (const c of online()) { const f = c.flow, dim = !f && isLoop(c.ra), x = add(c.key, c.name, f ? f.host : dim ? 'through V2Link' : c.ra, f ? f.port : dim ? '' : c.rp, 'TCP', c); x.dim = dim; x.n++; x.pids.add(c.pid); x.file = c.n; if (!isLoop(c.ra)) x.ips.add(c.ra); if (c.s === 'SYN_SENT') x.wait++; x.cc = (f && f.cc) || (isLoop(c.ra) ? '' : c.cc); x.way = f ? wayOf(f.out) : ROUTE_LABEL[c.route]; }
  for (const f of rt.flows.values()) if (f.p === 'udp' && f.key && rt.connected && rt.udp.has(f.lp)) { const x = add(f.key, f.name || f.n, f.host, f.port, 'UDP', f); x.n++; x.file = f.n; x.cc = f.cc; x.way = wayOf(f.out); }
  const own = rt.conns.filter((c) => c.route === 'tunnel'), p = activeProfile(); if (own.length) { const x = add('', 'V2Link', p && !p.auto ? p.name : 'VPN server', '', 'VPN', {}); x.key = own[0].path; x.n = own.reduce((a, c) => a + (c.count || 1), 0); x.way = ROUTE_LABEL.tunnel; x.own = true; x.cc = own[0].cc; }
  return [...all.values()];
}
const hostSub = (x) => { const ip = [...x.ips], one = ip[0] || '', name = rt.rdns[one] || ''; return x.own ? 'carries everything that goes through the VPN' : [x.p === 'UDP' ? 'UDP' : '', x.wait === x.n && x.n ? 'connecting…' : '', V2Common.isIp(x.host) ? (nameOf(x.host) ? x.host : one === x.host ? name : one) : one + (ip.length > 1 ? ` and ${ip.length - 1} more` : '')].filter(Boolean).map(esc).join(' · '); };

const PORT_USE = { 22: 'SSH', 53: 'DNS', 80: 'Web server', 135: 'Windows RPC', 137: 'NetBIOS names', 138: 'NetBIOS', 139: 'File sharing (old)', 443: 'Web server', 445: 'File sharing', 500: 'IPsec', 1900: 'Finds devices (SSDP)', 3306: 'MySQL', 3389: 'Remote Desktop', 3702: 'Finds devices (WSD)', 4500: 'IPsec', 5040: 'Connected devices', 5050: 'Connected devices', 5353: 'Finds devices (mDNS)', 5355: 'Finds devices (LLMNR)', 5357: 'Devices on the network (WSD)', 5432: 'PostgreSQL', 5985: 'Remote management', 7680: 'Shares Windows updates', 27015: 'Game server', 27036: 'Steam', 33060: 'MySQL' };
function portRows() {
  const all = new Map();
  for (const c of rt.conns) if (c.route === 'listen') { const k = `${c.p}:${c.lp}:${c.pid}`; let x = all.get(k); if (!x) all.set(k, x = { k, key: c.key, name: c.name, file: c.n, p: c.p, lp: c.lp, pid: c.pid, pids: new Set([c.pid]), svc: c.svc || '', own: !!c.own, addrs: new Set() }); x.addrs.add(c.la); }
  for (const x of all.values()) { x.near = [...x.addrs].every(isLoop); x.closed = state.firewall.ports.find((r) => r.enabled !== false && Number(r.port) === x.lp && (r.proto === 'ANY' || r.proto === x.p)) || null; x.use = PORT_USE[x.lp] || (x.lp >= 49664 && x.p === 'TCP' ? 'Windows RPC' : ''); }
  return [...all.values()];
}

const spark = (d) => { const m = Math.max(1, ...d); return `<svg class="days" viewBox="0 0 ${d.length * 5} 20" style="width:${Math.min(150, d.length * 5)}px" preserveAspectRatio="none">${d.map((x, i) => `<rect x="${i * 5}" y="${20 - Math.max(1, x / m * 19)}" width="3.5" height="${Math.max(1, x / m * 19)}" rx="1" opacity="${x ? .85 : .2}"/>`).join('')}</svg>`; };
/** what each program used, together with the other files of the same program */
function useRows() {
  const all = new Map(), blocked = blockedPrograms(); for (const r of (rt.use[rt.useDays] || { rows: [] }).rows) { const k = programKey(r.path), a = all.get(k); if (a) { a.down += r.down; a.up += r.up; a.bytes += r.bytes; a.days = a.days.map((x, i) => x + r.days[i]); a.about = a.about || r.about; } else all.set(k, { ...r, k, key: r.path, svc: r.path.includes('|') ? r.name : '', pids: new Set(), block: blockOf(blocked, r.path), fixed: isFixed(r.path) }); }
  for (const c of rt.conns) { const a = all.get(programKey(c.key)); if (a) a.pids.add(c.pid); } const top = Math.max(1, ...[...all.values()].map((r) => r.bytes)); for (const a of all.values()) a.part = a.bytes / top; return [...all.values()];
}

const fileSub = (a) => esc([a.svc ? 'Windows service' : exeOf(a.key), a.pids.size > 1 ? `${a.pids.size} processes` : '', !a.n && a.now && a.now[0] + a.now[1] < 100 ? 'not online now' : ''].filter(Boolean).join(' · '));
const VIEWS = {
  apps: {
    rows: appRows, every: 4000, linger: 12000, filter: (a, f) => f === 'blocked' ? !!a.block : !a.block && (a.way ? a.way[2] === f || (Object.keys(a.ways).length > 1) : false), find: (a) => [a.name, a.key, a.svc, ...[...a.ccs].flatMap((c) => [c, regionName(c)])], order: (a, b) => (b.day[0] + b.day[1]) - (a.day[0] + a.day[1]) || b.n - a.n || a.name.localeCompare(b.name), cls: (a) => a.block ? 'off' : '',
    cols: () => [{ k: 'app', t: 'App', text: true, sort: (a) => a.name, html: (a) => appCell(a.key, a.name, fileSub(a)) }, { k: 'now', t: 'Now', w: '112px', cls: 'num', sort: (a) => a.now[0] + a.now[1], html: (a) => rate(...a.now) }, { k: 'day', t: 'Today', w: '84px', cls: 'num', sort: (a) => a.day[0] + a.day[1], html: (a) => a.day[0] + a.day[1] ? `<span title="↓ ${bytes(a.day[0])}   ↑ ${bytes(a.day[1])}">${bytes(a.day[0] + a.day[1])}</span>` : dash },
      { k: 'n', t: 'Connections', w: '118px', cls: 'num low', sort: (a) => a.n, html: (a) => (a.n ? `${a.n}<br><span class="sub">${[...a.ccs].sort().slice(0, 4).map((c) => `<span title="${esc(regionName(c))}">${esc(c)}</span>`).join(' ') || '&nbsp;'}</span>` : dash) }, { k: 'way', t: 'Goes through', w: '116px', text: true, sort: (a) => a.block ? 'Blocked' : a.way ? a.way[0] : '~', html: wayCell }, { k: 'net', t: 'Internet', w: '74px', cls: 'mid-c', sort: (a) => a.block ? 1 : 0, html: netSwitch }, { k: 'more', t: '', w: '46px', html: () => more }],
    empty: () => rt.netFilter === 'blocked' ? 'No app is blocked. Switch “Internet” off next to an app and it can’t go online any more.' : 'Nothing found. An app that doesn’t run can be blocked under Firewall → Blocked.',
    note: () => `Switch “Internet” off and the app stays offline, also after its updates and while V2Link is closed. Search finds apps that are not online too. ${rt.usage.exact ? '' : 'Without administrator rights the amounts are estimates.'}`,
  },
  conns: {
    rows: connRows, every: 4000, linger: 6000, filter: (x, f) => x.way[2] === f, find: (x) => [x.name, x.file, x.host, ...x.ips, ...[...x.ips].map((i) => rt.rdns[i]), x.cc, x.cc && regionName(x.cc), String(x.port), x.p], order: (a, b) => (a.own ? 1 : 0) - (b.own ? 1 : 0) || a.name.localeCompare(b.name),
    cols: () => [{ k: 'app', t: 'App', w: '30%', text: true, sort: (x) => x.name, html: (x) => appCell(x.key, x.name, esc(x.svc ? 'Windows service' : x.own ? 'VPN tunnel' : exeOf(x.key))) }, { k: 'host', t: 'Goes to', text: true, sort: (x) => nameOf(x.host) || x.host, html: (x) => `<span class="${x.own || x.dim ? '' : 'mono-t'}">${esc(nameOf(x.host) || x.host)}</span>${x.port ? `<span class="sub">:${x.port}</span>` : ''}<br><span class="sub">${hostSub(x) || '&nbsp;'}</span>` }, { k: 'cc', t: 'Country', w: '82px', cls: 'low', text: true, sort: (x) => x.cc || '~', html: (x) => ccBadge(x.cc) || dash },
      { k: 'n', t: 'Open', w: '66px', cls: 'num', sort: (x) => x.n, html: (x) => String(x.n) }, { k: 'way', t: 'Goes through', w: '116px', text: true, sort: (x) => x.way[0], html: (x) => pill(x.way) }, { k: 'more', t: '', w: '46px', html: (x) => x.own ? '' : more }],
    empty: () => 'Nothing found.', note: () => rt.connected && !S().accessLog ? 'Turn on “Record visited sites” in Settings to see names here instead of addresses.' : 'Connections of one app to the same place are one line.',
  },
  sites: {
    rows: () => [...rt.sites.values()].map((x) => Object.assign(x, { k: `${x.host}:${x.port}`, way: wayOf(x.out), key: [...x.apps.values()].pop() || '' })), every: 2000, filter: (x, f) => x.way[2] === f, find: (x) => [x.host, nameOf(x.host), String(x.port), ...x.apps.keys(), x.cc, x.cc && regionName(x.cc)], order: (a, b) => b.at - a.at || a.host.localeCompare(b.host),
    cols: () => [{ k: 'host', t: 'Site or address', text: true, sort: (x) => nameOf(x.host) || x.host, html: (x) => `<span class="mono-t">${esc(nameOf(x.host) || x.host)}</span><span class="sub">:${x.port}</span>${nameOf(x.host) ? `<br><span class="sub">${esc(x.host)}</span>` : ''}` }, { k: 'app', t: 'App', w: '27%', text: true, sort: (x) => [...x.apps.keys()].join(), html: (x) => { const a = [...x.apps.keys()]; return a.length ? `<div class="appcell one">${appIcon(x.key, a[a.length - 1])}<span>${esc(a.slice().sort().join(', '))}</span></div>` : dash; } }, { k: 'count', t: 'Requests', w: '86px', cls: 'num low', sort: (x) => x.count, html: (x) => String(x.count) }, { k: 'last', t: 'Last seen', w: '92px', cls: 'num', sort: (x) => x.last, html: (x) => new Date(x.last).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' }) },
      { k: 'way', t: 'Goes through', w: '116px', text: true, sort: (x) => x.way[0], html: (x) => pill(x.way) }, { k: 'more', t: '', w: '46px', html: () => more }],
    empty: () => !S().accessLog ? 'Turn on “Record visited sites” in Settings to see them here.' : rt.connected ? 'Nothing yet. Open a site and it appears here.' : 'Connect to see sites.', note: () => rt.sites.size ? 'Every site and address apps asked V2Link for, the newest on top. The list is gone when V2Link closes.' : '',
  },
  usage: {
    rows: useRows, every: 6000, find: (a) => [a.name, a.key], order: (a, b) => b.bytes - a.bytes || a.name.localeCompare(b.name), cls: (a) => a.block ? 'off' : '',
    cols: () => [{ k: 'app', t: 'App', text: true, sort: (a) => a.name, html: (a) => appCell(a.key, a.name, esc(a.svc ? 'Windows service' : a.file)) }, { k: 'down', t: 'Download', w: '94px', cls: 'num low', sort: (a) => a.down, html: (a) => bytes(a.down) }, { k: 'up', t: 'Upload', w: '94px', cls: 'num low', sort: (a) => a.up, html: (a) => bytes(a.up) }, { k: 'all', t: 'Together', w: '170px', sort: (a) => a.bytes, html: (a) => `<div class="part"><b>${a.about ? '≈ ' : ''}${bytes(a.bytes)}</b><span class="bar"><i style="width:${Math.max(1.5, a.part * 100).toFixed(1)}%"></i></span></div>` },
      ...(rt.useDays > 1 ? [{ k: 'days', t: 'Day by day', w: '172px', cls: 'low', html: (a) => spark(a.days) }] : []), { k: 'net', t: 'Internet', w: '74px', cls: 'mid-c', sort: (a) => a.block ? 1 : 0, html: netSwitch }, { k: 'more', t: '', w: '46px', html: () => more }],
    empty: () => rt.use[rt.useDays] ? 'Nothing found. V2Link counts while it runs.' : 'Counting…',
    note: (rows) => { const u = rt.use[rt.useDays]; return rows.length && u ? `${bytes(rows.reduce((a, r) => a + r.bytes, 0))} altogether${u.since ? ', counted since ' + new Date(u.since + 'T00:00').toLocaleDateString([], { day: 'numeric', month: 'long' }) : ''} while V2Link runs. Traffic inside your home and this PC doesn’t count.${u.exact ? '' : ' Without administrator rights the amounts are estimates.'}` : ''; },
  },
  ports: {
    rows: portRows, every: 4000, find: (x) => [x.name, x.file, String(x.lp), x.p, x.use, ...x.addrs], order: (a, b) => (a.near - b.near) || a.lp - b.lp,
    cols: () => [{ k: 'port', t: 'Port', w: '92px', sort: (x) => x.lp, html: (x) => `<span class="mono-t">${x.lp}</span><span class="sub"> ${x.p}</span>` }, { k: 'use', t: 'Used for', w: '24%', cls: 'low', text: true, sort: (x) => x.use || '~', html: (x) => x.use ? esc(x.use) : dash }, { k: 'app', t: 'App', text: true, sort: (x) => x.name, html: (x) => appCell(x.key, x.name, esc(x.svc ? 'Windows service' : x.file)) }, { k: 'scope', t: 'Reachable from', w: '122px', text: true, sort: (x) => x.near ? 'b' : 'a', html: (x) => x.near ? pill(['This PC only', 'local']) : pill(['Your network', 'listen']) },
      { k: 'fw', t: 'Open', w: '74px', cls: 'mid-c', sort: (x) => x.closed ? 1 : 0, html: (x) => x.near || x.own ? dash : `<label class="switch" title="${x.closed ? 'Closed for other devices. Switch on to open it again' : 'Open. Switch off to close it for other devices'}"><input type="checkbox" ${x.closed ? '' : 'checked'} aria-label="Port ${x.lp}"><i></i></label>` }, { k: 'more', t: '', w: '46px', html: () => more }],
    empty: () => 'Nothing found.', note: () => 'Programs wait for visitors on these ports. Other devices reach the ones marked “Your network”; close what you don’t need.',
  },
};

function renderNetwork(opt = {}) {
  const v = rt.netView, V = VIEWS[v], t = $('netTable'), q = $('netSearch').value.trim().toLowerCase(), f = rt.netFilter, now = opt && opt.now;
  seg($('netView'), v); seg($('netFilter'), f); seg($('usageDays'), String(rt.useDays)); $('netFilter').classList.toggle('hidden', !V.filter); $('usageDays').classList.toggle('hidden', v !== 'usage');
  netTiles(); const cols = V.cols(), all = V.rows(), rows = all.filter((x) => (!V.filter || f === 'all' || V.filter(x, f)) && (!q || V.find(x).some((s) => s && String(s).toLowerCase().includes(q))));
  const max = 400, cut = rows.length > max ? rows.sort((a, b) => V.order(a, b)).slice(0, max) : rows;
  calmTable(t, cols, cut, { view: v + (v === 'usage' ? rt.useDays : ''), key: (x) => x.k, sort: rt.sorts[v] || null, order: V.order, every: V.every, linger: V.linger, cls: V.cls, empty: V.empty(), now,
    onSort: (k) => { rt.sorts[v] = nextSort(rt.sorts[v], cols, k); renderNetwork({ now: true }); }, onMenu: (x, cx, cy) => activityMenu(v, x, cx, cy), onSwitch: (x, on, el) => netSwitched(v, x, on, el) });
  const note = [rt.paused ? 'Paused.' : '', rows.length > max ? `The first ${max} of ${rows.length}.` : '', V.note(all)].filter(Boolean).join(' '); if ($('netNote').textContent !== note) { $('netNote').textContent = note; $('netNote').title = note; }
  loadIcons(cut.map((x) => x.key)); if (v === 'conns') loadRdns(cut.filter((x) => V2Common.isIp(x.host)).map((x) => x.host)); if (v === 'sites') loadRdns(cut.filter((x) => V2Common.isIp(x.host)).map((x) => x.host));
}
function netTiles() {
  const on = online(), apps = new Set(on.filter((c) => c.route !== 'blocked').map((c) => programKey(c.key))), names = [...new Map(on.map((c) => [programKey(c.key), c.name])).values()].sort((a, b) => a.localeCompare(b)), ccs = [...new Set(on.map((c) => c.cc || (c.flow && c.flow.cc)).filter((x) => x && x !== 'LAN'))].sort();
  const all = Object.values(rt.usage.apps || {}), down = all.reduce((a, u) => a + u[0], 0), up = all.reduce((a, u) => a + u[1], 0), day = all.reduce((a, u) => a + u[2] + u[3], 0), vpn = on.filter((c) => c.route === 'vpn').length, off = [...blockedPrograms().values()], ips = state.firewall.ips.filter((x) => x.enabled !== false).length;
  const tile = (go, k, b, small) => `<button class="sum" data-tile="${go}"><span class="k">${k}</span><b>${b}</b><small title="${esc(small)}">${esc(small) || '&nbsp;'}</small></button>`;
  morph($('netSummary'), tile('usage', 'Right now', `<i class="d">↓</i>${speed(down)}`, `↑ ${speed(up)} · ${bytes(day)} today`) + tile('apps', 'Apps online', apps.size, names.join(', ')) + tile('conns', 'Connections', on.length, rt.connected ? `${vpn} through the VPN` : 'without the VPN') + tile('sites', 'Countries', ccs.length, ccs.map((c) => regionName(c)).join(', ')) + tile('blocked', 'Kept offline', off.length, off.length ? [...new Set(off.map((b) => b.item.title || String(b.item.name || exeOf(b.path)).replace(/\.exe$/i, '')))].join(', ') : ips ? `${ips} blocked ${ips === 1 ? 'address' : 'addresses'}` : 'no app is blocked'));
}
$('netSummary').onclick = (e) => { const b = e.target.closest('[data-tile]'); if (!b) return; rt.netFilter = b.dataset.tile === 'blocked' ? 'blocked' : 'all'; showNet(b.dataset.tile === 'blocked' ? 'apps' : b.dataset.tile); };
function showNet(v, search) { rt.netView = v; if (search != null) $('netSearch').value = search; rt.netSeen = ''; renderNetwork({ now: true }); refreshConns(true); }
onSeg($('netView'), (v) => showNet(v));
onSeg($('netFilter'), (v) => { rt.netFilter = v; renderNetwork({ now: true }); });
onSeg($('usageDays'), (v) => { rt.useDays = +v; showNet('usage'); });
/** all programs that run, asked for when somebody looks for one */
async function loadRunning() { if (rt.runningAt && Date.now() - rt.runningAt < 8000) return; rt.runningAt = Date.now(); const l = await api('running').catch(() => null); if (!l) return; rt.running = l; if (rt.page === 'network' && rt.netView === 'apps' && $('netSearch').value.trim()) renderNetwork({ now: true }); if ($('pickSheet').classList.contains('open')) renderPick(); }
$('netSearch').addEventListener('input', () => { if ($('netSearch').value.trim()) loadRunning(); renderNetwork({ now: true }); });
$('refreshConns').onclick = async () => { const b = $('refreshConns'); b.classList.add('spin'); await refreshConns(true); renderNetwork({ now: true }); setTimeout(() => b.classList.remove('spin'), 350); };
$('pauseBtn').onclick = () => { rt.paused = !rt.paused; $('pauseBtn').innerHTML = icon(rt.paused ? 'play' : 'pause'); $('pauseBtn').classList.toggle('filled', rt.paused); $('pauseBtn').title = rt.paused ? 'Go on' : 'Pause live updates'; renderNetwork(); if (!rt.paused) refreshConns(true); };
pages.network = { show: (tab) => { if (tab) rt.netView = VIEWS[tab] ? tab : 'apps'; rt.netSeen = ''; renderNetwork({ now: true }); refreshConns(true); } };

// ---------- one switch: no internet for a program ----------
async function netSwitched(view, x, on, el) {
  if (view === 'ports') { if (on) { fwRemove('ports', x.closed.id); toast(`Port ${x.lp} is open again`); } else if (!(await fwAddPort(x.lp, x.p, x.name))) el.checked = true; renderNetwork(); return; }
  if (!(on ? await unblockApp(x) : await blockApp(x.key, x.name))) el.checked = !on;
  renderNetwork();
}
/** Keeps a program offline with Windows Firewall: also after its updates, and while V2Link is closed. Returns true when it is done. */
async function blockApp(key, name, sure) {
  const info = await api('programInfo', { path: key }).catch(() => ({ files: [], name: name || exeOf(key) })); name = name || info.name;
  if (info.own) { toast('V2Link can’t block itself', 'err'); return false; }
  if (info.needed) { toast('Windows can’t go online without this part', 'err'); return false; }
  if (state.firewall.apps.some((a) => a.enabled !== false && programKey(a.path) === programKey(key))) { toast(`${name} is already offline`); return true; }
  if (!sure && key.includes('|') && !(await confirmBox(`Keep “${name}” offline?`, 'This is a part of Windows. Features that need it can stop working until you give it the internet back.', { ok: 'Keep offline', danger: true }))) return false;
  if (!rt.info.admin) { // V2Link starts again as administrator and does it then
    if (await confirmBox('Administrator rights needed', `Only an administrator can keep a program offline. Restart V2Link as administrator and take ${name} offline?`, { ok: 'Restart' })) { state.blockNext = { key, name, at: Date.now() }; elevate(rt.connected); }
    return false;
  }
  state.firewall.apps = state.firewall.apps.filter((a) => programKey(a.path) !== programKey(key)); state.firewall.apps.push({ id: uid(), path: key, name: exeOf(key), title: name, files: info.files, enabled: true });
  const r = await fwChanged(); if (!r) { state.firewall.apps = state.firewall.apps.filter((a) => programKey(a.path) !== programKey(key)); save(); renderFirewall(); reconnectSoon(); return false; } // Windows said no (that was shown), so nothing here may say “blocked”
  toast(r.off ? `${name} is offline while V2Link runs. Windows Firewall is switched off` : `${name} is offline now`, r.off ? '' : 'ok'); return true;
}
async function unblockApp(x, sure) {
  const all = blockedPrograms(), seen = new Set(), of = () => blockOf(all, x.key) || (x.block && !seen.has(x.block.item) ? x.block : null); let b = of(); if (!b) return true;
  if (b.by === 'fw' && !rt.info.admin && !sure) { // the rule in Windows Firewall can only be taken back by an administrator
    if (await confirmBox('Administrator rights needed', `${x.name} was taken offline with Windows Firewall. Restart V2Link as administrator and give it the internet back?`, { ok: 'Restart' })) { state.blockNext = { key: x.key, name: x.name, back: true, at: Date.now() }; elevate(rt.connected); }
    return false;
  }
  while (b && !seen.has(b.item)) {
    const { item } = b; seen.add(item); if (b.by === 'fw') state.firewall.apps = state.firewall.apps.filter((a) => a !== item); else if (b.by === 'rule') deleteRule(item.id); else await guardDecide(b.path, 'forget');
    for (const [k, v] of all) if (v.item === item) all.delete(k); b = of();
  }
  const r = await fwChanged(); if (r || !rt.info.admin) toast(`${x.name} can go online again`, 'ok'); return true;
}
ready.push(() => { const b = state.blockNext; if (!b) return; delete state.blockNext; save(); if (rt.info.admin && Date.now() - b.at < 180000) b.back ? unblockApp({ key: b.key, name: b.name }) : blockApp(b.key, b.name, true); }); // asked for before V2Link restarted as administrator

async function endProgram(x) {
  const info = await api('programInfo', { path: x.key }).catch(() => ({ pids: [] })), pids = [...new Set([...x.pids, ...(info.pids || [])])]; if (!pids.length) { toast(`${x.name} is not running`); return; } const svc = !!x.svc;
  if (!(await confirmBox(svc ? `Stop ${x.name}?` : `End ${x.name}?`, svc ? 'This is a service, a program that works in the background. Windows may start it again by itself. To keep it off the internet, switch “Internet” off instead.' : `${pids.length > 1 ? `All ${pids.length} processes of it end. ` : ''}Unsaved work in this program will be lost.`, { ok: svc ? 'Stop' : 'End', danger: true }))) return;
  try { await api('endProcess', { pids }); toast(`${x.name} ${svc ? 'stopped' : 'ended'}`, 'ok'); setTimeout(() => refreshConns(true), 500); } catch (e) { toast(e.message, 'err'); }
}

// ---------- the menu of a row ----------
function registrable(host) {
  const p = host.split('.'); if (p.length <= 2) return host; const two = p.slice(-2).join('.');
  return /^(co|com|org|net|ac|gov|edu)\.[a-z]{2}$/.test(two) ? p.slice(-3).join('.') : two;
}
async function copy(text) { await api('copy', { text }); toast('Copied', 'ok'); }
function activityMenu(view, x, cx, cy) {
  const admin = rt.info.admin ? '' : ' · administrator', path = String(x.key || '').split('|')[0], file = path.includes('\\'), items = [];
  const ways = (type, value, extra = {}) => [['Send through the VPN', 'vpn', 'proxy'], ['Send directly, without the VPN', 'direct', 'direct'], ...(type === 'app' ? [] : [['Block in V2Link', 'block', 'block']])].map(([label, ic, action]) => ({ label, icon: ic, action: () => upsertRule(normalizeRule({ type, value, action, ...extra })) }));
  const place = (host) => {
    const ip = V2Common.isIp(host), base = ip ? host : registrable(host); items.push(...ways(ip ? 'ip' : 'domain', base)); if (!ip && base !== host) items.push({ label: `Only ${host}…`, icon: 'more', action: () => openRule(null, { type: 'domain', value: host }) });
    if (ip && nameOf(host)) items.push({ label: `Choose a way for ${registrable(nameOf(host))}…`, icon: 'more', action: () => openRule(null, { type: 'domain', value: registrable(nameOf(host)) }) });
    if (ip) items.push({ label: 'Block this address for every app' + admin, icon: 'fire', action: () => fwAddIp(host, rt.rdns[host] || x.name || '') });
  };
  const program = () => {
    if (x.own) return; const b = blockOf(blockedPrograms(), x.key); if (!isFixed(x.key)) items.push(b ? { label: `Give ${x.name} the internet back`, icon: 'unlock', action: async () => { await unblockApp(x); renderNetwork(); } } : { label: `Keep ${x.name} offline` + admin, icon: 'fire', action: async () => { await blockApp(x.key, x.name); renderNetwork(); } });
  };
  const route = () => { if (file && !x.own && !x.key.includes('|')) items.push({ label: `Choose a way for ${x.name}…`, icon: 'more', action: () => openRule(null, { type: 'app', value: exeOf(x.key), path }) }); };
  const rest = () => { if (file) items.push({ label: 'Show the file', icon: 'folder', action: () => api('reveal', { path }) }, { label: 'Copy the path', icon: 'copy', action: () => copy(path) }); if (x.pids && x.pids.size && !x.own && !isFixed(x.key)) items.push({ label: x.svc ? 'Stop the service' : 'End the program', icon: 'kill', danger: true, action: () => endProgram(x) }); };
  if (view === 'conns') {
    if (x.own) return; items.push({ head: `${x.name} → ${nameOf(x.host) || x.host}` }); if (!x.dim) place(x.host); items.push('-'); program(); route(); items.push('-'); if (!x.dim) items.push({ label: V2Common.isIp(x.host) ? 'Copy the address' : 'Copy the name', icon: 'copy', action: () => copy(x.host) });
    const ip = [...x.ips][0]; if (ip && !V2Common.isIp(x.host)) items.push({ label: 'Copy the address', icon: 'copy', action: () => copy(ip) }); if (ip) items.push({ label: 'Look up the address online', icon: 'web', action: () => api('openUrl', { url: 'https://ipinfo.io/' + encodeURIComponent(ip) }) }); items.push('-'); rest();
  } else if (view === 'sites') {
    items.push({ head: nameOf(x.host) || x.host }); place(x.host); items.push('-'); if (x.apps.size) items.push({ label: 'Show the app', icon: 'more', action: () => showNet('apps', [...x.apps.keys()].pop()) }); items.push({ label: 'Copy', icon: 'copy', action: () => copy(x.host) }); if (!V2Common.isIp(x.host)) items.push({ label: 'Open in the browser', icon: 'web', action: () => api('openUrl', { url: 'https://' + x.host }) });
  } else if (view === 'ports') {
    items.push({ head: `${x.p} port ${x.lp} · ${x.name}` }); if (!x.near && !x.own) items.push(x.closed ? { label: 'Open the port again', icon: 'unlock', action: () => fwRemove('ports', x.closed.id) } : { label: 'Close the port for other devices' + admin, icon: 'lock', action: () => fwAddPort(x.lp, x.p, x.name) }); program(); items.push('-'); rest();
  } else {
    items.push({ head: x.name }); program(); items.push('-'); if (file && !x.key.includes('|')) items.push(...ways('app', exeOf(x.key), { path })); route(); items.push('-');
    items.push({ label: 'Show its connections', icon: 'more', action: () => { rt.netFilter = 'all'; showNet('conns', x.name); } }); if (file) items.push({ label: 'Allow it when the kill switch is on', icon: 'unlock', action: () => ksAddApp(path) }); items.push('-'); rest();
  }
  showMenu(cx, cy, items.filter((it, i, a) => it !== '-' || (i > 1 && i < a.length - 1 && a[i - 1] !== '-')));
}

// ---------- Home: online right now, data used today ----------
function renderActivity() {
  const box = $('homeActivity'), since = Date.now() - 600000, recent = rt.connected ? [...rt.sites.values()].filter((x) => x.last > since).sort((a, b) => b.at - a.at).slice(0, 40) : [];
  if (recent.length) { loadRdns(recent.filter((x) => V2Common.isIp(x.host)).map((x) => x.host)); calmList(box, recent, (x) => `s:${x.host}:${x.port}`, (x) => { const a = [...x.apps.keys()], [label, cls] = wayOf(x.out); return `<button class="row act-row" data-go-net="sites">${a.length ? appIcon([...x.apps.values()].pop(), a[a.length - 1]) : `<span class="type-ico domain">${TYPE_ICON.domain}</span>`}<span class="row-main"><span class="row-title">${esc(nameOf(x.host) || x.host)}</span><span class="row-sub">${esc(a.join(', ') || 'port ' + x.port)}</span></span><span class="pill ${cls}">${esc(label)}</span></button>`; }); return; }
  const apps = new Map(); for (const c of online()) if (String(c.key).includes('\\')) { const k = programKey(c.key), a = apps.get(k) || { k, key: c.key, name: c.name, n: 0 }; a.n += c.count || 1; apps.set(k, a); }
  calmList(box, [...apps.values()].sort((a, b) => a.name.localeCompare(b.name)).slice(0, 30), (a) => 'a:' + a.k, (a) => `<button class="row act-row" data-go-net="apps">${appIcon(a.key, a.name)}<span class="row-main"><span class="row-title">${esc(a.name)}</span></span><span class="row-value">${a.n} connection${a.n > 1 ? 's' : ''}</span></button>`, { empty: '<div class="row plain"><span class="row-sub">Connect to see which sites and apps are using the network.</span></div>' });
}
$('homeActivity').onclick = (e) => { const b = e.target.closest('[data-go-net]'); if (b) go('network:' + b.dataset.goNet); };

async function renderHomeUse(known) {
  if (rt.page !== 'home' || document.hidden) return; if (!known || !rt.use[1]) { const u = await api('dataUse', { days: 1 }).catch(() => null); if (!u) return; rt.use[1] = u; }
  const was = rt.useDays; rt.useDays = 1; const rows = useRows().sort((a, b) => b.bytes - a.bytes).slice(0, 6); rt.useDays = was; loadIcons(rows.map((r) => r.key));
  calmList($('homeUsage'), rows, (r) => r.k, (r) => `<div class="row use-row" style="min-height:42px">${appIcon(r.key, r.name)}<span class="row-main"><span class="row-title">${esc(r.name)}</span><span class="bar"><i style="width:${Math.max(2, r.part * 100).toFixed(1)}%;background:var(--accent)"></i></span></span><span class="row-value num">${r.about ? '≈ ' : ''}${bytes(r.bytes)}</span></div>`, { empty: '<div class="empty-row">V2Link starts counting now.</div>' });
}
$('homeUsageAll').onclick = () => go('network:usage');
setInterval(() => renderHomeUse(), 10000); ready.push(() => setTimeout(renderHomeUse, 1500));
